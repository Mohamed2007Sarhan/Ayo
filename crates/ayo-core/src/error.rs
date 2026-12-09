use thiserror::Error;

pub type Result<T> = std::result::Result<T, AyoError>;

#[derive(Debug, Error)]
pub enum AyoError {
    #[error("API key is missing. Set NVIDIA_API_KEY or save a key in Settings.")]
    MissingApiKey,
    #[error("authentication failed (HTTP {0}). Check your API key.")]
    Auth(u16),
    #[error("rate limited by the provider{}", .retry_after_secs.map(|s| format!(" (retry after {s}s)")).unwrap_or_default())]
    RateLimited { retry_after_secs: Option<u64> },
    #[error("provider returned HTTP {status}: {message}")]
    Api { status: u16, message: String },
    #[error("network error: {0}")]
    Network(String),
    #[error("request timed out after {0}s")]
    Timeout(u64),
    #[error("request cancelled")]
    Cancelled,
    #[error("malformed response from provider: {0}")]
    Protocol(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("database error: {0}")]
    Database(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("action requires confirmation and was not approved: {0}")]
    NotApproved(String),
    #[error("tool error: {0}")]
    Tool(String),
    #[error("i/o error: {0}")]
    Io(String),
}

impl AyoError {
    /// Whether retrying the same request could plausibly succeed.
    pub fn is_retryable(&self) -> bool {
        match self {
            AyoError::Network(_) | AyoError::Timeout(_) | AyoError::RateLimited { .. } => true,
            AyoError::Api { status, .. } => *status >= 500,
            _ => false,
        }
    }
}

impl From<rusqlite::Error> for AyoError {
    fn from(e: rusqlite::Error) -> Self {
        AyoError::Database(e.to_string())
    }
}
impl From<std::io::Error> for AyoError {
    fn from(e: std::io::Error) -> Self {
        AyoError::Io(e.to_string())
    }
}
impl From<serde_json::Error> for AyoError {
    fn from(e: serde_json::Error) -> Self {
        AyoError::Protocol(e.to_string())
    }
}
