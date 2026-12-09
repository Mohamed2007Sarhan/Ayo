mod common;
use ayo_core::ai::provider::collect;
use ayo_core::ai::retry::RetryPolicy;
use ayo_core::ai::*;
use ayo_core::AyoError;
use common::*;
use futures_util::StreamExt;
use serde_json::json;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const KEY: &str = "nvapi-TESTKEY0123456789ABCDEFGH";

fn provider(mock: &Mock) -> OpenAiCompatProvider {
    let mut cfg = ProviderConfig::nvidia(Some(KEY.into()));
    cfg.chat_url = mock.url();
    cfg.request_timeout = Duration::from_secs(3);
    cfg.idle_timeout = Duration::from_secs(3);
    cfg.retry = RetryPolicy { max_attempts: 3, base_delay: Duration::from_millis(5), max_delay: Duration::from_millis(50) };
    OpenAiCompatProvider::new(cfg).unwrap()
}

fn req(text: &str) -> ChatRequest {
    ChatRequest { messages: vec![ChatMessage::user(text)], ..Default::default() }
}

fn weather_tool() -> ToolDefinition {
    ToolDefinition { name: "list_dir".into(), description: "list".into(), parameters: json!({"type":"object","properties":{"path":{"type":"string"}}}) }
}

#[tokio::test]
async fn streams_text_reasoning_usage_and_sends_spec_baseline() {
    let mock = Mock::start(vec![sse(&[reasoning("think "), delta("Hel"), delta("lo"), finish("stop"), usage(10, 2)])]).await;
    let p = provider(&mock);
    let mut s = p.stream_chat(req("hi"), CancellationToken::new()).await.unwrap();
    let mut evs = vec![];
    while let Some(e) = s.next().await { evs.push(e.unwrap()); }
    assert_eq!(evs[0], StreamEvent::Reasoning("think ".into()));
    assert_eq!(evs[1], StreamEvent::Text("Hel".into()));
    assert_eq!(evs[2], StreamEvent::Text("lo".into()));
    assert!(evs.contains(&StreamEvent::Usage(Usage { prompt_tokens: 10, completion_tokens: 2, total_tokens: 12 })));
    assert_eq!(evs.last().unwrap(), &StreamEvent::Done { finish_reason: Some("stop".into()) });

    let b = mock.body(0);
    assert_eq!(b["model"], "nvidia/nemotron-3.5-super-vl-120b-a12b");
    assert_eq!(b["temperature"], 1.0);
    assert!((b["top_p"].as_f64().unwrap() - 0.95).abs() < 1e-6);
    assert_eq!(b["max_tokens"], 16384);
    assert_eq!(b["seed"], 42);
    assert_eq!(b["stream"], true);
    assert_eq!(b["chat_template_kwargs"]["enable_thinking"], true);
    assert_eq!(b["messages"][0]["role"], "user");
    assert_eq!(b["messages"][0]["content"], "hi");
    assert!(b.get("parallel_tool_calls").is_none(), "must not be sent without tools");
    let h = mock.headers(0);
    assert!(h.contains(&format!("authorization: bearer {}", KEY.to_lowercase())), "{h}");
    assert!(h.contains("accept: text/event-stream"));
}

#[tokio::test]
async fn text_arrives_progressively_not_buffered() {
    let resp = Resp {
        status: 200,
        headers: sse_headers(),
        steps: vec![
            Step::Send(format!("data: {}\n\n", delta("first")).into_bytes()),
            Step::Delay(Duration::from_millis(400)),
            Step::Send(format!("data: {}\n\ndata: [DONE]\n\n", delta("second")).into_bytes()),
        ],
        hang_before_headers: false,
    };
    let mock = Mock::start(vec![resp]).await;
    let p = provider(&mock);
    let t0 = Instant::now();
    let mut s = p.stream_chat(req("x"), CancellationToken::new()).await.unwrap();
    let first = s.next().await.unwrap().unwrap();
    assert_eq!(first, StreamEvent::Text("first".into()));
    assert!(t0.elapsed() < Duration::from_millis(300), "first token must not wait for the full response");
    let rest = collect(s).await.unwrap();
    assert_eq!(rest.text, "second");
}

#[tokio::test]
async fn event_split_across_tcp_chunks_is_reassembled() {
    let full = format!("data: {}\n\ndata: [DONE]\n\n", delta("héllo 日本"));
    let bytes = full.into_bytes();
    let mid = bytes.len() / 2; // lands inside the JSON / possibly inside a multibyte char
    let resp = Resp {
        status: 200,
        headers: sse_headers(),
        steps: vec![Step::Send(bytes[..mid].to_vec()), Step::Delay(Duration::from_millis(50)), Step::Send(bytes[mid..].to_vec())],
        hang_before_headers: false,
    };
    let mock = Mock::start(vec![resp]).await;
    let r = collect(provider(&mock).stream_chat(req("x"), CancellationToken::new()).await.unwrap()).await.unwrap();
    assert_eq!(r.text, "héllo 日本");
}

#[tokio::test]
async fn parallel_tool_calls_are_assembled_from_deltas() {
    let c = |v: serde_json::Value| json!({"choices":[{"index":0,"delta":{"tool_calls":v},"finish_reason":null}]}).to_string();
    let mock = Mock::start(vec![sse(&[
        c(json!([{"index":0,"id":"call_a","type":"function","function":{"name":"list_dir","arguments":""}}])),
        c(json!([{"index":1,"id":"call_b","type":"function","function":{"name":"list_dir","arguments":""}}])),
        c(json!([{"index":0,"function":{"arguments":"{\"path\":"}}])),
        c(json!([{"index":1,"function":{"arguments":"{\"path\":\"/tmp\"}"}}])),
        c(json!([{"index":0,"function":{"arguments":"\"/home\"}"}}])),
        finish("tool_calls"),
    ])])
    .await;
    let p = provider(&mock);
    let mut rq = req("list two dirs");
    rq.tools = vec![weather_tool()];
    let r = collect(p.stream_chat(rq, CancellationToken::new()).await.unwrap()).await.unwrap();
    assert_eq!(r.tool_calls.len(), 2);
    assert_eq!(r.tool_calls[0], ToolCall { id: "call_a".into(), name: "list_dir".into(), arguments: "{\"path\":\"/home\"}".into() });
    assert_eq!(r.tool_calls[1].arguments, "{\"path\":\"/tmp\"}");
    assert_eq!(r.finish_reason.as_deref(), Some("tool_calls"));
    let b = mock.body(0);
    assert_eq!(b["parallel_tool_calls"], true);
    assert_eq!(b["tools"][0]["function"]["name"], "list_dir");
}

#[tokio::test]
async fn multiple_images_are_sent_as_content_parts() {
    let mock = Mock::start(vec![sse(&[delta("ok"), finish("stop")])]).await;
    let m = ChatMessage::user("compare").with_image_data_url("data:image/png;base64,AAAA").with_image_data_url("data:image/png;base64,BBBB");
    let rq = ChatRequest { messages: vec![m], ..Default::default() };
    collect(provider(&mock).stream_chat(rq, CancellationToken::new()).await.unwrap()).await.unwrap();
    let parts = mock.body(0)["messages"][0]["content"].clone();
    assert_eq!(parts[0], json!({"type":"text","text":"compare"}));
    assert_eq!(parts[1]["type"], "image_url");
    assert_eq!(parts[1]["image_url"]["url"], "data:image/png;base64,AAAA");
    assert_eq!(parts[2]["image_url"]["url"], "data:image/png;base64,BBBB");
}

#[tokio::test]
async fn missing_key_fails_fast_without_network() {
    let mock = Mock::start(vec![]).await;
    let mut cfg = ProviderConfig::nvidia(None);
    cfg.chat_url = mock.url();
    let p = OpenAiCompatProvider::new(cfg).unwrap();
    let e = p.stream_chat(req("x"), CancellationToken::new()).await.err().unwrap();
    assert!(matches!(e, AyoError::MissingApiKey));
    assert_eq!(mock.count(), 0);
}

#[tokio::test]
async fn auth_failure_is_not_retried() {
    let mock = Mock::start(vec![json(401, json!({"error":{"message":"bad key"}})), json(200, json!({}))]).await;
    let e = provider(&mock).stream_chat(req("x"), CancellationToken::new()).await.err().unwrap();
    assert!(matches!(e, AyoError::Auth(401)), "{e:?}");
    assert_eq!(mock.count(), 1);
}

#[tokio::test]
async fn rate_limit_is_retried_honouring_retry_after() {
    let mut limited = json(429, json!({"error":{"message":"slow down"}}));
    limited.headers.push(("Retry-After".into(), "0".into()));
    let mock = Mock::start(vec![limited, sse(&[delta("ok"), finish("stop")])]).await;
    let r = collect(provider(&mock).stream_chat(req("x"), CancellationToken::new()).await.unwrap()).await.unwrap();
    assert_eq!(r.text, "ok");
    assert_eq!(mock.count(), 2);
}

#[tokio::test]
async fn server_errors_retry_then_succeed() {
    let mock = Mock::start(vec![text(503, "unavailable"), text(502, "bad gateway"), sse(&[delta("fine"), finish("stop")])]).await;
    let r = collect(provider(&mock).stream_chat(req("x"), CancellationToken::new()).await.unwrap()).await.unwrap();
    assert_eq!(r.text, "fine");
    assert_eq!(mock.count(), 3);
}

#[tokio::test]
async fn persistent_server_errors_stop_after_max_attempts() {
    let mock = Mock::start(vec![text(500, "x"), text(500, "x"), text(500, "x"), text(500, "x")]).await;
    let e = provider(&mock).stream_chat(req("x"), CancellationToken::new()).await.err().unwrap();
    assert!(matches!(e, AyoError::Api { status: 500, .. }), "{e:?}");
    assert_eq!(mock.count(), 3, "max_attempts=3");
}

#[tokio::test]
async fn unsupported_optional_param_is_dropped_and_remembered() {
    let rejection = json(400, json!({"error":{"message":"Unsupported parameter: parallel_tool_calls"}}));
    let mock = Mock::start(vec![rejection, sse(&[delta("a"), finish("stop")]), sse(&[delta("b"), finish("stop")])]).await;
    let p = provider(&mock);
    let mut rq = req("x");
    rq.tools = vec![weather_tool()];
    let r = collect(p.stream_chat(rq.clone(), CancellationToken::new()).await.unwrap()).await.unwrap();
    assert_eq!(r.text, "a");
    assert_eq!(mock.count(), 2);
    assert_eq!(mock.body(0)["parallel_tool_calls"], true);
    assert!(mock.body(1).get("parallel_tool_calls").is_none());
    assert!(mock.body(1).get("tools").is_some(), "only the rejected param is removed");
    assert_eq!(p.disabled_params(), vec!["parallel_tool_calls"]);
    // later requests skip it without another round trip
    collect(p.stream_chat(rq, CancellationToken::new()).await.unwrap()).await.unwrap();
    assert_eq!(mock.count(), 3);
    assert!(mock.body(2).get("parallel_tool_calls").is_none());
}

#[tokio::test]
async fn unrelated_400_is_reported_not_papered_over() {
    let mock = Mock::start(vec![json(400, json!({"error":{"message":"messages: content too long"}}))]).await;
    let p = provider(&mock);
    let e = p.stream_chat(req("x"), CancellationToken::new()).await.err().unwrap();
    assert!(matches!(&e, AyoError::Api { status: 400, message } if message.contains("too long")), "{e:?}");
    assert_eq!(mock.count(), 1);
    assert!(p.disabled_params().is_empty());
}

#[tokio::test]
async fn cancel_mid_stream_ends_promptly() {
    let resp = Resp {
        status: 200,
        headers: sse_headers(),
        steps: vec![Step::Send(format!("data: {}\n\n", delta("partial")).into_bytes()), Step::Hang],
        hang_before_headers: false,
    };
    let mock = Mock::start(vec![resp]).await;
    let cancel = CancellationToken::new();
    let mut s = provider(&mock).stream_chat(req("x"), cancel.clone()).await.unwrap();
    assert_eq!(s.next().await.unwrap().unwrap(), StreamEvent::Text("partial".into()));
    let t0 = Instant::now();
    cancel.cancel();
    let next = s.next().await.unwrap();
    assert!(matches!(next, Err(AyoError::Cancelled)));
    assert!(t0.elapsed() < Duration::from_millis(500));
    assert!(s.next().await.is_none(), "stream is finished after cancel");
}

#[tokio::test]
async fn cancel_while_waiting_for_headers() {
    let mock = Mock::start(vec![Resp { status: 200, headers: vec![], steps: vec![], hang_before_headers: true }]).await;
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move { tokio::time::sleep(Duration::from_millis(100)).await; c2.cancel(); });
    let t0 = Instant::now();
    let e = provider(&mock).stream_chat(req("x"), cancel).await.err().unwrap();
    assert!(matches!(e, AyoError::Cancelled), "{e:?}");
    assert!(t0.elapsed() < Duration::from_secs(1));
}

#[tokio::test]
async fn header_timeout_is_reported() {
    let mock = Mock::start((0..3).map(|_| Resp { status: 200, headers: vec![], steps: vec![], hang_before_headers: true }).collect()).await;
    let mut cfg = ProviderConfig::nvidia(Some(KEY.into()));
    cfg.chat_url = mock.url();
    cfg.request_timeout = Duration::from_millis(150);
    cfg.retry = RetryPolicy { max_attempts: 1, ..Default::default() };
    let e = OpenAiCompatProvider::new(cfg).unwrap().stream_chat(req("x"), CancellationToken::new()).await.err().unwrap();
    assert!(matches!(e, AyoError::Timeout(_)), "{e:?}");
}

#[tokio::test]
async fn stalled_stream_hits_idle_timeout() {
    let resp = Resp { status: 200, headers: sse_headers(), steps: vec![Step::Send(format!("data: {}\n\n", delta("a")).into_bytes()), Step::Hang], hang_before_headers: false };
    let mock = Mock::start(vec![resp]).await;
    let mut cfg = ProviderConfig::nvidia(Some(KEY.into()));
    cfg.chat_url = mock.url();
    cfg.idle_timeout = Duration::from_millis(200);
    let mut s = OpenAiCompatProvider::new(cfg).unwrap().stream_chat(req("x"), CancellationToken::new()).await.unwrap();
    assert!(matches!(s.next().await.unwrap(), Ok(StreamEvent::Text(_))));
    assert!(matches!(s.next().await.unwrap(), Err(AyoError::Timeout(_))));
}

#[tokio::test]
async fn truncated_stream_is_an_error_not_a_silent_success() {
    let resp = Resp { status: 200, headers: sse_headers(), steps: vec![Step::Send(format!("data: {}\n\n", delta("cut off")).into_bytes())], hang_before_headers: false };
    let mock = Mock::start(vec![resp]).await;
    let r = collect(provider(&mock).stream_chat(req("x"), CancellationToken::new()).await.unwrap()).await;
    assert!(matches!(r, Err(AyoError::Protocol(_))), "{r:?}");
}

#[tokio::test]
async fn in_stream_error_object_is_surfaced() {
    let mock = Mock::start(vec![sse(&[delta("a"), json!({"error":{"message":"model overloaded"}}).to_string()])]).await;
    let r = collect(provider(&mock).stream_chat(req("x"), CancellationToken::new()).await.unwrap()).await;
    assert!(matches!(&r, Err(AyoError::Api { message, .. }) if message.contains("overloaded")), "{r:?}");
}

#[tokio::test]
async fn non_streaming_json_response_is_handled() {
    let body = json!({"choices":[{"message":{"role":"assistant","content":"whole","reasoning_content":"why"},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":1}});
    let mock = Mock::start(vec![json(200, body)]).await;
    let r = collect(provider(&mock).stream_chat(req("x"), CancellationToken::new()).await.unwrap()).await.unwrap();
    assert_eq!(r.text, "whole");
    assert_eq!(r.reasoning, "why");
    assert_eq!(r.usage.unwrap().total_tokens, 4);
}

#[tokio::test]
async fn api_key_never_leaks_into_errors_or_debug() {
    let mock = Mock::start(vec![json(400, json!({"error":{"message":format!("bad request from {KEY}")}}))]).await;
    let p = provider(&mock);
    let e = p.stream_chat(req("x"), CancellationToken::new()).await.err().unwrap();
    assert!(!e.to_string().contains("TESTKEY"), "{e}");
    assert!(!format!("{:?}", p.config()).contains("TESTKEY"));
}

#[tokio::test]
async fn health_check_reports_model_presence_and_auth_errors() {
    let listed = json(200, json!({"data":[{"id":"other"},{"id":"nvidia/nemotron-3.5-super-vl-120b-a12b"}]}));
    let mock = Mock::start(vec![listed, json(401, json!({}))]).await;
    // health URL is derived from chat_url: <base>/v1/models, which our mock serves for any path
    let p = provider(&mock);
    let h = p.health_check(CancellationToken::new()).await.unwrap();
    assert_eq!(h.model_listed, Some(true));
    let e = p.health_check(CancellationToken::new()).await.err().unwrap();
    assert!(matches!(e, AyoError::Auth(401)));
}
