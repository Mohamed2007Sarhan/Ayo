//! Tiny scripted HTTP/1.1 mock server (no external deps) used to test providers
//! against realistic wire behaviour: chunk splits, stalls, hangs, error codes.
#![allow(dead_code)]
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub enum Step {
    Send(Vec<u8>),
    Delay(Duration),
    /// Keep the connection open and silent (until the client goes away).
    Hang,
}

pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub steps: Vec<Step>,
    /// Hang before writing anything (simulates a server that never answers).
    pub hang_before_headers: bool,
}

#[derive(Clone, Debug)]
pub struct Recorded {
    pub headers: String,
    pub body: Value,
    pub path: String,
    pub raw: String,
}

pub struct Mock {
    pub addr: std::net::SocketAddr,
    pub requests: Arc<Mutex<Vec<Recorded>>>,
}

impl Mock {
    pub fn url(&self) -> String { format!("http://{}/v1/chat/completions", self.addr) }
    pub fn count(&self) -> usize { self.requests.lock().unwrap().len() }
    pub fn body(&self, i: usize) -> Value { self.requests.lock().unwrap()[i].body.clone() }
    pub fn headers(&self, i: usize) -> String { self.requests.lock().unwrap()[i].headers.clone() }
    pub fn path(&self, i: usize) -> String { self.requests.lock().unwrap()[i].path.clone() }
    pub fn raw(&self, i: usize) -> String { self.requests.lock().unwrap()[i].raw.clone() }

    pub async fn start(responses: Vec<Resp>) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::new(Mutex::new(std::collections::VecDeque::from(responses)));
        let reqs = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let reqs = reqs.clone();
                let queue = queue.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let header_end = loop {
                        let n = match sock.read(&mut tmp).await { Ok(0) | Err(_) => return, Ok(n) => n };
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") { break p + 4; }
                    };
                    let head = String::from_utf8_lossy(&buf[..header_end]).to_lowercase();
                    let len = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                    while buf.len() < header_end + len {
                        let n = match sock.read(&mut tmp).await { Ok(0) | Err(_) => return, Ok(n) => n };
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = serde_json::from_slice(&buf[header_end..header_end + len]).unwrap_or(Value::Null);
                    let path = String::from_utf8_lossy(&buf[..header_end]).lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("").to_string();
                    let raw = String::from_utf8_lossy(&buf[header_end..header_end + len]).into_owned();
                    reqs.lock().unwrap().push(Recorded { headers: head, body, path, raw });
                    let resp = queue.lock().unwrap().pop_front().unwrap_or_else(|| text(500, "no scripted response"));
                    if resp.hang_before_headers {
                        loop { tokio::time::sleep(Duration::from_secs(3600)).await; }
                    }
                    let mut head = format!("HTTP/1.1 {} X\r\nConnection: close\r\n", resp.status);
                    for (k, v) in &resp.headers { head.push_str(&format!("{k}: {v}\r\n")); }
                    head.push_str("\r\n");
                    if sock.write_all(head.as_bytes()).await.is_err() { return; }
                    for step in resp.steps {
                        match step {
                            Step::Send(b) => { if sock.write_all(&b).await.is_err() || sock.flush().await.is_err() { return; } }
                            Step::Delay(d) => tokio::time::sleep(d).await,
                            Step::Hang => loop { tokio::time::sleep(Duration::from_secs(3600)).await; },
                        }
                    }
                    let _ = sock.shutdown().await;
                });
            }
        });
        Mock { addr, requests }
    }
}

pub fn sse_headers() -> Vec<(String, String)> {
    vec![("Content-Type".into(), "text/event-stream".into())]
}

/// SSE response that sends each data payload as one event, then `[DONE]`, then closes.
pub fn sse(events: &[String]) -> Resp {
    let mut steps: Vec<Step> = events.iter().map(|e| Step::Send(format!("data: {e}\n\n").into_bytes())).collect();
    steps.push(Step::Send(b"data: [DONE]\n\n".to_vec()));
    Resp { status: 200, headers: sse_headers(), steps, hang_before_headers: false }
}

pub fn text(status: u16, body: &str) -> Resp {
    Resp {
        status,
        headers: vec![("Content-Type".into(), "application/json".into()), ("Content-Length".into(), body.len().to_string())],
        steps: vec![Step::Send(body.as_bytes().to_vec())],
        hang_before_headers: false,
    }
}

pub fn json(status: u16, v: Value) -> Resp { text(status, &v.to_string()) }

pub fn delta(content: &str) -> String {
    serde_json::json!({"choices":[{"index":0,"delta":{"content":content},"finish_reason":null}]}).to_string()
}
pub fn reasoning(content: &str) -> String {
    serde_json::json!({"choices":[{"index":0,"delta":{"reasoning_content":content},"finish_reason":null}]}).to_string()
}
pub fn finish(reason: &str) -> String {
    serde_json::json!({"choices":[{"index":0,"delta":{},"finish_reason":reason}]}).to_string()
}
pub fn usage(p: u64, c: u64) -> String {
    serde_json::json!({"choices":[],"usage":{"prompt_tokens":p,"completion_tokens":c,"total_tokens":p+c}}).to_string()
}
