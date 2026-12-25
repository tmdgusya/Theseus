use serde::{Deserialize, Serialize};

/// Every way a request can fail. Callers branch on the variant, never on the message.
///
/// Messages never contain credentials: request headers are not echoed anywhere.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AiError {
    /// The model or the provider's safety layer declined. Partial output may exist.
    #[error("the model refused the request")]
    Refusal,
    /// The caller cancelled.
    #[error("aborted")]
    Aborted,
    /// Missing or rejected credentials (401/403, or no key where one is required).
    #[error("authentication failed: {message}")]
    Auth { message: String },
    /// 429 after the retries ran out.
    #[error("rate limited: {message}")]
    RateLimited {
        message: String,
        retry_after_ms: Option<u64>,
    },
    /// Any other non-success HTTP status.
    #[error("http {status}: {message}")]
    Http { status: u16, message: String },
    /// An error the provider reported inside an accepted stream (overloaded, etc).
    #[error("provider error: {message}")]
    Provider { message: String },
    /// The provider sent something this adapter cannot read, or the stream ended early.
    #[error("protocol error: {message}")]
    Protocol { message: String },
    /// Connection-level failure.
    #[error("transport error: {message}")]
    Transport { message: String },
    /// Bad catalog, unknown model or alias, unregistered api.
    #[error("config error: {message}")]
    Config { message: String },
}

impl AiError {
    /// Whether resending the same request may succeed.
    pub fn is_retryable(&self) -> bool {
        match self {
            AiError::RateLimited { .. } | AiError::Transport { .. } => true,
            AiError::Http { status, .. } => *status == 408 || *status >= 500,
            _ => false,
        }
    }

    pub(crate) fn config(message: impl Into<String>) -> Self {
        AiError::Config {
            message: message.into(),
        }
    }

    pub(crate) fn protocol(message: impl Into<String>) -> Self {
        AiError::Protocol {
            message: message.into(),
        }
    }
}

/// What is wrong in `text`, and on which line, for a file a person wrote. The error's own display
/// quotes the line, and some messages the value: either may hold a key.
pub fn toml_flaw(text: &str, e: &toml::de::Error) -> String {
    let mut why = e.message().replace('\n', ", ");
    if let Some((from, to)) = why.find("string \"").zip(why.rfind("\", expected"))
        && from < to
    {
        why.replace_range(from + "string".len()..=to, "");
    }
    match e.span() {
        Some(at) => format!("line {}: {why}", line_at(text, at.start)),
        None => why,
    }
}

/// The line, from 1, that holds the byte at `at`.
pub(crate) fn line_at(text: &str, at: usize) -> usize {
    let before = &text.as_bytes()[..at.min(text.len())];
    before.iter().filter(|b| **b == b'\n').count() + 1
}
