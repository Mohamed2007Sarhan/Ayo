//! OpenAI-compatible chat-completions provider (NVIDIA Nemotron is the default preset).
//!
//! Behaviour that matters:
//! * real SSE streaming, with cancellation and an idle (stall) timeout;
//! * retry with exponential backoff for network errors, 429 and 5xx — only
//!   *before* streaming starts, so output is never duplicated;
//! * capability fallback: if the server rejects an optional parameter
//!   (`parallel_tool_calls`, `chat_template_kwargs`, `seed`, `stream_options`)
//!   we drop just that parameter, remember it, and retry;
//! * the API key never appears in `Debug` output or error messages.
use crate::ai::provider::*;
use crate::ai::retry::RetryPolicy;
use crate::ai::sse::SseParser;
use crate::ai::types::*;
use crate::security::{redact_exact, redact_secrets, SecretStore, NVIDIA_KEY_NAME};
use crate::{AyoError, Result};
use async_trait::async_trait;
use bytes::Bytes;
use futures_util::{stream, Stream, StreamExt};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

pub const NVIDIA_BASE_URL: &str = "https://integrate.api.nvidia.com/v1/chat/completions";
pub const NVIDIA_DEFAULT_MODEL: &str = "nvidia/nemotron-3.5-super-vl-120b-a12b";

#[derive(Clone)]
pub struct ProviderConfig {
    pub id: String,
    /// Full chat-completions URL.
    pub chat_url: String,
    pub api_key: Option<String>,
    pub model: String,
    /// Max wait for response headers.
    pub request_timeout: Duration,
    /// Max silence between stream chunks before the stream is considered stalled.
    pub idle_timeout: Duration,
    pub retry: RetryPolicy,
    pub capabilities: ProviderCapabilities,
}

impl std::fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderConfig")
            .field("id", &self.id)
            .field("chat_url", &self.chat_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl ProviderConfig {
    /// NVIDIA Nemotron preset (the default model).
    pub fn nvidia(api_key: Option<String>) -> Self {
        Self {
            id: "nvidia".into(),
            chat_url: NVIDIA_BASE_URL.into(),
            api_key: api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()),
            model: NVIDIA_DEFAULT_MODEL.into(),
            request_timeout: Duration::from_secs(60),
            idle_timeout: Duration::from_secs(90),
            retry: RetryPolicy::default(),
            capabilities: ProviderCapabilities { streaming: true, vision: true, tools: true, thinking: true },
        }
    }

    pub fn nvidia_from_store(store: &dyn SecretStore) -> Result<Self> {
        Ok(Self::nvidia(store.get(NVIDIA_KEY_NAME)?))
    }
}

/// Optional request fields that some deployments reject, with the words that identify them in an error body.
const OPTIONAL_PARAMS: &[(&str, &[&str])] = &[
    ("parallel_tool_calls", &["parallel_tool_calls"]),
    ("chat_template_kwargs", &["chat_template_kwargs", "enable_thinking"]),
    ("seed", &["seed"]),
    ("stream_options", &["stream_options", "include_usage"]),
];

pub struct OpenAiCompatProvider {
    cfg: ProviderConfig,
    client: reqwest::Client,
    disabled: Mutex<HashSet<&'static str>>,
}

struct Failure {
    err: AyoError,
    retry_after: Option<Duration>,
    body: String,
}

impl OpenAiCompatProvider {
    pub fn new(cfg: ProviderConfig) -> Result<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .user_agent(concat!("ayo-linux/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| AyoError::Network(e.to_string()))?;
        Ok(Self { cfg, client, disabled: Mutex::new(HashSet::new()) })
    }

    pub fn nvidia(api_key: Option<String>) -> Result<Self> {
        Self::new(ProviderConfig::nvidia(api_key))
    }

    pub fn config(&self) -> &ProviderConfig { &self.cfg }

    /// Optional parameters this provider has learned the server does not accept.
    pub fn disabled_params(&self) -> Vec<&'static str> {
        let mut v: Vec<_> = self.disabled.lock().unwrap().iter().copied().collect();
        v.sort();
        v
    }

    pub fn build_body(&self, req: &ChatRequest) -> Value {
        let p = &req.params;
        let disabled = self.disabled.lock().unwrap();
        let mut b = Map::new();
        b.insert("model".into(), json!(self.cfg.model));
        b.insert("messages".into(), Value::Array(req.messages.iter().map(|m| m.to_json()).collect()));
        b.insert("temperature".into(), json!(p.temperature));
        b.insert("top_p".into(), json!(p.top_p));
        b.insert("max_tokens".into(), json!(p.max_tokens));
        b.insert("stream".into(), json!(p.stream));
        if let Some(seed) = p.seed {
            if !disabled.contains("seed") { b.insert("seed".into(), json!(seed)); }
        }
        if p.enable_thinking && !disabled.contains("chat_template_kwargs") {
            b.insert("chat_template_kwargs".into(), json!({"enable_thinking": true}));
        }
        if p.stream && !disabled.contains("stream_options") {
            b.insert("stream_options".into(), json!({"include_usage": true}));
        }
        if !req.tools.is_empty() && self.cfg.capabilities.tools {
            b.insert("tools".into(), Value::Array(req.tools.iter().map(|t| t.to_json()).collect()));
            b.insert("tool_choice".into(), json!("auto"));
            // Sending parallel_tool_calls without tools is rejected by OpenAI-style servers.
            if p.parallel_tool_calls && !disabled.contains("parallel_tool_calls") {
                b.insert("parallel_tool_calls".into(), json!(true));
            }
        }
        Value::Object(b)
    }

    fn clean(&self, s: &str) -> String {
        let mut s = redact_secrets(s);
        if let Some(k) = &self.cfg.api_key { s = redact_exact(&s, k); }
        if s.chars().count() > 500 { s = s.chars().take(500).collect::<String>() + "…"; }
        s
    }

    fn net_err(&self, e: reqwest::Error) -> AyoError {
        if e.is_timeout() { AyoError::Timeout(self.cfg.request_timeout.as_secs()) } else { AyoError::Network(self.clean(&e.to_string())) }
    }

    async fn send_once(&self, body: &Value, stream: bool, cancel: &CancellationToken) -> std::result::Result<reqwest::Response, Failure> {
        let mut rb = self.client.post(&self.cfg.chat_url).json(body);
        if let Some(k) = &self.cfg.api_key { rb = rb.bearer_auth(k); }
        if stream { rb = rb.header("Accept", "text/event-stream"); }
        let sent = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Failure { err: AyoError::Cancelled, retry_after: None, body: String::new() }),
            r = tokio::time::timeout(self.cfg.request_timeout, rb.send()) => r,
        };
        let resp = match sent {
            Err(_) => return Err(Failure { err: AyoError::Timeout(self.cfg.request_timeout.as_secs()), retry_after: None, body: String::new() }),
            Ok(Err(e)) => return Err(Failure { err: self.net_err(e), retry_after: None, body: String::new() }),
            Ok(Ok(r)) => r,
        };
        let status = resp.status();
        if status.is_success() { return Ok(resp); }
        let retry_after = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        let text = resp.text().await.unwrap_or_default();
        let message = serde_json::from_str::<Value>(&text).ok().and_then(|v| {
            v.pointer("/error/message").or_else(|| v.get("detail")).or_else(|| v.get("message")).and_then(|m| m.as_str().map(str::to_owned))
        }).unwrap_or_else(|| text.clone());
        let code = status.as_u16();
        let err = match code {
            401 | 403 => AyoError::Auth(code),
            429 => AyoError::RateLimited { retry_after_secs: retry_after },
            _ => AyoError::Api { status: code, message: self.clean(&message) },
        };
        Err(Failure { err, retry_after: retry_after.map(Duration::from_secs), body: text })
    }

    /// If the error body names optional parameters we sent, disable them. Returns true if anything changed.
    fn learn_unsupported(&self, status: u16, body_text: &str, sent: &Value) -> bool {
        if status != 400 && status != 422 { return false; }
        let lower = body_text.to_lowercase();
        let mut disabled = self.disabled.lock().unwrap();
        let mut changed = false;
        for (param, words) in OPTIONAL_PARAMS {
            if sent.get(*param).is_some() && !disabled.contains(param) && words.iter().any(|w| lower.contains(w)) {
                disabled.insert(*param);
                changed = true;
            }
        }
        changed
    }

    async fn open(&self, req: &ChatRequest, cancel: &CancellationToken) -> Result<reqwest::Response> {
        if self.cfg.api_key.is_none() { return Err(AyoError::MissingApiKey); }
        let mut attempt = 0u32;
        loop {
            if cancel.is_cancelled() { return Err(AyoError::Cancelled); }
            attempt += 1;
            let body = self.build_body(req);
            match self.send_once(&body, req.params.stream, cancel).await {
                Ok(r) => return Ok(r),
                Err(f) => {
                    if let AyoError::Api { status, .. } = &f.err {
                        if self.learn_unsupported(*status, &f.body, &body) {
                            attempt -= 1; // capability fallback is not a failed attempt
                            continue;
                        }
                    }
                    if f.err.is_retryable() && attempt < self.cfg.retry.max_attempts {
                        let delay = self.cfg.retry.delay_for(attempt, f.retry_after);
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return Err(AyoError::Cancelled),
                            _ = tokio::time::sleep(delay) => {}
                        }
                        continue;
                    }
                    return Err(f.err);
                }
            }
        }
    }
}

// ---------- response assembly ----------

#[derive(Default)]
struct PartialCall { id: String, name: String, args: String }

#[derive(Default)]
struct Assembler {
    calls: BTreeMap<u64, PartialCall>,
    usage: Option<Usage>,
    finish_reason: Option<String>,
    done: bool,
}

fn content_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Array(parts) => {
            let s: String = parts.iter().filter_map(|p| p.get("text").and_then(|t| t.as_str())).collect();
            if s.is_empty() { None } else { Some(s) }
        }
        _ => None,
    }
}

fn parse_usage(v: &Value) -> Option<Usage> {
    let u = v.get("usage")?;
    if u.is_null() { return None; }
    let g = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
    let (p, c) = (g("prompt_tokens"), g("completion_tokens"));
    let t = u.get("total_tokens").and_then(|x| x.as_u64()).unwrap_or(p + c);
    Some(Usage { prompt_tokens: p, completion_tokens: c, total_tokens: t })
}

impl Assembler {
    fn finalize(&mut self, out: &mut VecDeque<Result<StreamEvent>>) {
        if self.done { return; }
        self.done = true;
        for (idx, c) in std::mem::take(&mut self.calls) {
            if c.name.is_empty() { continue; }
            let id = if c.id.is_empty() { format!("call_{idx}") } else { c.id };
            out.push_back(Ok(StreamEvent::ToolCall(ToolCall { id, name: c.name, arguments: if c.args.is_empty() { "{}".into() } else { c.args } })));
        }
        if let Some(u) = self.usage.take() { out.push_back(Ok(StreamEvent::Usage(u))); }
        out.push_back(Ok(StreamEvent::Done { finish_reason: self.finish_reason.take() }));
    }

    fn handle_data(&mut self, data: &str, out: &mut VecDeque<Result<StreamEvent>>) {
        if self.done { return; }
        let data = data.trim();
        if data == "[DONE]" { self.finalize(out); return; }
        let v: Value = match serde_json::from_str(data) {
            Ok(v) => v,
            Err(e) => {
                out.push_back(Err(AyoError::Protocol(format!("invalid JSON in stream: {e}"))));
                self.done = true;
                return;
            }
        };
        if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
            let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("provider reported an error mid-stream");
            out.push_back(Err(AyoError::Api { status: 200, message: redact_secrets(msg) }));
            self.done = true;
            return;
        }
        if let Some(u) = parse_usage(&v) { self.usage = Some(u); }
        let Some(choice) = v.get("choices").and_then(|c| c.get(0)) else { return };
        if let Some(delta) = choice.get("delta") {
            if let Some(t) = delta.get("reasoning_content").or_else(|| delta.get("reasoning")).and_then(content_text) {
                out.push_back(Ok(StreamEvent::Reasoning(t)));
            }
            if let Some(t) = delta.get("content").and_then(content_text) {
                out.push_back(Ok(StreamEvent::Text(t)));
            }
            if let Some(tcs) = delta.get("tool_calls").and_then(|t| t.as_array()) {
                for tc in tcs {
                    let idx = tc.get("index").and_then(|i| i.as_u64()).unwrap_or(0);
                    let e = self.calls.entry(idx).or_default();
                    if let Some(id) = tc.get("id").and_then(|i| i.as_str()) { if e.id.is_empty() { e.id = id.to_string(); } }
                    if let Some(f) = tc.get("function") {
                        if let Some(n) = f.get("name").and_then(|n| n.as_str()) { if e.name.is_empty() { e.name = n.to_string(); } }
                        if let Some(a) = f.get("arguments").and_then(|a| a.as_str()) { e.args.push_str(a); }
                    }
                }
            }
        }
        if let Some(fr) = choice.get("finish_reason").and_then(|f| f.as_str()) { self.finish_reason = Some(fr.to_string()); }
    }

    /// Convert a complete (non-streamed) response body into events.
    fn from_full(&mut self, v: &Value, out: &mut VecDeque<Result<StreamEvent>>) {
        if let Some(u) = parse_usage(v) { self.usage = Some(u); }
        if let Some(choice) = v.get("choices").and_then(|c| c.get(0)) {
            if let Some(m) = choice.get("message") {
                if let Some(t) = m.get("reasoning_content").or_else(|| m.get("reasoning")).and_then(content_text) { out.push_back(Ok(StreamEvent::Reasoning(t))); }
                if let Some(t) = m.get("content").and_then(content_text) { out.push_back(Ok(StreamEvent::Text(t))); }
                if let Some(tcs) = m.get("tool_calls").and_then(|t| t.as_array()) {
                    for (i, tc) in tcs.iter().enumerate() {
                        let e = self.calls.entry(i as u64).or_default();
                        e.id = tc.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        e.name = tc.pointer("/function/name").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        e.args = tc.pointer("/function/arguments").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    }
                }
            }
            self.finish_reason = choice.get("finish_reason").and_then(|f| f.as_str()).map(String::from);
        }
        self.finalize(out);
    }
}

type ByteStream = Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>;

struct StreamState {
    body: ByteStream,
    parser: SseParser,
    asm: Assembler,
    pending: VecDeque<Result<StreamEvent>>,
    cancel: CancellationToken,
    idle: Duration,
    finished: bool,
    secret: Option<String>,
}

async fn next_event(st: &mut StreamState) -> Option<Result<StreamEvent>> {
    loop {
        if let Some(ev) = st.pending.pop_front() {
            if ev.is_err() { st.finished = true; st.pending.clear(); }
            return Some(ev);
        }
        if st.finished || st.asm.done { return None; }
        let next = tokio::select! {
            biased;
            _ = st.cancel.cancelled() => { st.finished = true; return Some(Err(AyoError::Cancelled)); }
            r = tokio::time::timeout(st.idle, st.body.next()) => r,
        };
        match next {
            Err(_) => { st.finished = true; return Some(Err(AyoError::Timeout(st.idle.as_secs()))); }
            Ok(Some(Err(e))) => {
                st.finished = true;
                let mut m = redact_secrets(&e.to_string());
                if let Some(k) = &st.secret { m = redact_exact(&m, k); }
                return Some(Err(AyoError::Network(m)));
            }
            Ok(Some(Ok(bytes))) => {
                for ev in st.parser.feed(&bytes) { st.asm.handle_data(&ev.data, &mut st.pending); }
            }
            Ok(None) => {
                for ev in st.parser.finish() { st.asm.handle_data(&ev.data, &mut st.pending); }
                if !st.asm.done {
                    if st.asm.finish_reason.is_some() {
                        st.asm.finalize(&mut st.pending);
                    } else {
                        st.pending.push_back(Err(AyoError::Protocol("stream ended before the model finished (connection dropped or response truncated)".into())));
                    }
                }
                st.finished = true;
            }
        }
    }
}

#[async_trait]
impl ModelProvider for OpenAiCompatProvider {
    fn id(&self) -> &str { &self.cfg.id }
    fn model(&self) -> &str { &self.cfg.model }
    fn capabilities(&self) -> ProviderCapabilities { self.cfg.capabilities.clone() }

    async fn stream_chat(&self, req: ChatRequest, cancel: CancellationToken) -> Result<StreamHandle> {
        if req.messages.is_empty() { return Err(AyoError::InvalidInput("no messages".into())); }
        if req.messages.iter().any(|m| m.has_images()) && !self.cfg.capabilities.vision {
            return Err(AyoError::InvalidInput("this provider does not support images".into()));
        }
        let resp = self.open(&req, &cancel).await?;
        let is_sse = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).map(|v| v.contains("text/event-stream")).unwrap_or(false);
        if !is_sse {
            // Server ignored stream=true (or stream=false was requested): parse the full body.
            let bytes = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(AyoError::Cancelled),
                r = tokio::time::timeout(self.cfg.idle_timeout.max(Duration::from_secs(30)), resp.bytes()) => match r {
                    Err(_) => return Err(AyoError::Timeout(self.cfg.idle_timeout.as_secs())),
                    Ok(r) => r.map_err(|e| self.net_err(e))?,
                },
            };
            let v: Value = serde_json::from_slice(&bytes).map_err(|e| AyoError::Protocol(format!("response is neither an event stream nor JSON: {e}")))?;
            let mut out = VecDeque::new();
            Assembler::default().from_full(&v, &mut out);
            return Ok(Box::pin(stream::iter(out)));
        }
        let state = StreamState {
            body: Box::pin(resp.bytes_stream()),
            parser: SseParser::new(),
            asm: Assembler::default(),
            pending: VecDeque::new(),
            cancel,
            idle: self.cfg.idle_timeout,
            finished: false,
            secret: self.cfg.api_key.clone(),
        };
        Ok(Box::pin(stream::unfold(state, |mut st| async move { next_event(&mut st).await.map(|ev| (ev, st)) })))
    }

    async fn health_check(&self, cancel: CancellationToken) -> Result<HealthInfo> {
        let key = self.cfg.api_key.as_ref().ok_or(AyoError::MissingApiKey)?;
        let url = format!("{}/models", self.cfg.chat_url.trim_end_matches("/chat/completions"));
        let start = Instant::now();
        let r = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(AyoError::Cancelled),
            r = tokio::time::timeout(self.cfg.request_timeout, self.client.get(&url).bearer_auth(key).send()) => r,
        };
        let resp = r.map_err(|_| AyoError::Timeout(self.cfg.request_timeout.as_secs()))?.map_err(|e| self.net_err(e))?;
        let latency_ms = start.elapsed().as_millis();
        let code = resp.status().as_u16();
        if code == 401 || code == 403 { return Err(AyoError::Auth(code)); }
        if !resp.status().is_success() {
            let t = resp.text().await.unwrap_or_default();
            return Err(AyoError::Api { status: code, message: self.clean(&t) });
        }
        let v: Option<Value> = resp.json().await.ok();
        let model_listed = v.and_then(|v| v.get("data").and_then(|d| d.as_array()).map(|a| a.iter().any(|m| m.get("id").and_then(|i| i.as_str()) == Some(self.cfg.model.as_str()))));
        Ok(HealthInfo { latency_ms, model_listed })
    }
}
