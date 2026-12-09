use crate::ai::types::*;
use crate::Result;
use async_trait::async_trait;
use futures_util::{Stream, StreamExt};
use std::pin::Pin;
use tokio_util::sync::CancellationToken;

pub type StreamHandle = Pin<Box<dyn Stream<Item = Result<StreamEvent>> + Send>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderCapabilities {
    pub streaming: bool,
    pub vision: bool,
    pub tools: bool,
    pub thinking: bool,
}

#[derive(Debug, Clone)]
pub struct HealthInfo {
    pub latency_ms: u128,
    /// `Some(true/false)` if the server listed models and we could check ours; `None` if unknown.
    pub model_listed: Option<bool>,
}

#[async_trait]
pub trait ModelProvider: Send + Sync {
    fn id(&self) -> &str;
    fn model(&self) -> &str;
    fn capabilities(&self) -> ProviderCapabilities;
    /// Start a completion. Cancelling `cancel` ends the stream promptly with `AyoError::Cancelled`.
    async fn stream_chat(&self, req: ChatRequest, cancel: CancellationToken) -> Result<StreamHandle>;
    async fn health_check(&self, cancel: CancellationToken) -> Result<HealthInfo>;
}

/// A fully collected response.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CollectedResponse {
    pub text: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Option<Usage>,
    pub finish_reason: Option<String>,
}

pub async fn collect(mut stream: StreamHandle) -> Result<CollectedResponse> {
    let mut r = CollectedResponse::default();
    while let Some(ev) = stream.next().await {
        match ev? {
            StreamEvent::Text(t) => r.text.push_str(&t),
            StreamEvent::Reasoning(t) => r.reasoning.push_str(&t),
            StreamEvent::ToolCall(c) => r.tool_calls.push(c),
            StreamEvent::Usage(u) => r.usage = Some(u),
            StreamEvent::Done { finish_reason } => r.finish_reason = finish_reason,
        }
    }
    Ok(r)
}
