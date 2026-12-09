use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text { text: String },
    ImageUrl { image_url: ImageUrl },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageUrl {
    pub url: String,
}

/// A tool call requested by the model (fully assembled).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Raw JSON string of arguments, exactly as produced by the model.
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatMessage {
    pub role: Role,
    pub content: Vec<ContentPart>,
    /// Set on assistant messages that requested tools.
    pub tool_calls: Vec<ToolCall>,
    /// Set on Role::Tool messages.
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Self { role, content: vec![ContentPart::Text { text: text.into() }], tool_calls: vec![], tool_call_id: None }
    }
    pub fn system(t: impl Into<String>) -> Self { Self::text(Role::System, t) }
    pub fn user(t: impl Into<String>) -> Self { Self::text(Role::User, t) }
    pub fn assistant(t: impl Into<String>) -> Self { Self::text(Role::Assistant, t) }
    pub fn tool_result(call_id: impl Into<String>, t: impl Into<String>) -> Self {
        let mut m = Self::text(Role::Tool, t);
        m.tool_call_id = Some(call_id.into());
        m
    }
    pub fn with_image_data_url(mut self, data_url: impl Into<String>) -> Self {
        self.content.push(ContentPart::ImageUrl { image_url: ImageUrl { url: data_url.into() } });
        self
    }
    pub fn has_images(&self) -> bool {
        self.content.iter().any(|p| matches!(p, ContentPart::ImageUrl { .. }))
    }

    /// OpenAI-compatible JSON. Text-only messages use a plain string for
    /// maximum server compatibility; multimodal messages use content parts.
    pub fn to_json(&self) -> Value {
        let role = serde_json::to_value(self.role).unwrap();
        let content: Value = if !self.has_images() {
            let joined: String = self
                .content
                .iter()
                .filter_map(|p| if let ContentPart::Text { text } = p { Some(text.as_str()) } else { None })
                .collect::<Vec<_>>()
                .join("\n");
            Value::String(joined)
        } else {
            serde_json::to_value(&self.content).unwrap()
        };
        let mut obj = json!({ "role": role, "content": content });
        if !self.tool_calls.is_empty() {
            obj["tool_calls"] = Value::Array(
                self.tool_calls
                    .iter()
                    .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments}}))
                    .collect(),
            );
        }
        if let Some(id) = &self.tool_call_id {
            obj["tool_call_id"] = Value::String(id.clone());
        }
        obj
    }
}

/// Tool definition advertised to the model (OpenAI "function" format).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    /// JSON Schema for the arguments object.
    pub parameters: Value,
}

impl ToolDefinition {
    pub fn to_json(&self) -> Value {
        json!({"type":"function","function":{"name":self.name,"description":self.description,"parameters":self.parameters}})
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenerationParams {
    pub temperature: f32,
    pub top_p: f32,
    pub max_tokens: u32,
    pub seed: Option<u64>,
    pub enable_thinking: bool,
    pub parallel_tool_calls: bool,
    pub stream: bool,
}

impl Default for GenerationParams {
    /// Baseline from the project spec.
    fn default() -> Self {
        Self { temperature: 1.0, top_p: 0.95, max_tokens: 16384, seed: Some(42), enable_thinking: true, parallel_tool_calls: true, stream: true }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ChatRequest {
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDefinition>,
    pub params: GenerationParams,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

/// Events produced while streaming a completion.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    /// Visible answer text.
    Text(String),
    /// Model "thinking" text (reasoning_content), shown separately from the answer.
    Reasoning(String),
    /// Fully assembled tool call (emitted once the stream finishes).
    ToolCall(ToolCall),
    Usage(Usage),
    /// Stream ended. `finish_reason` is whatever the server reported.
    Done { finish_reason: Option<String> },
}
