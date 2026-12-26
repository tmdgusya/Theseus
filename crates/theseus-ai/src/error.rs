use serde::{Deserialize, Serialize};
use theseus_lang::{Lang, Phrase};
use toml::Spanned;
use toml::de::{DeTable, DeValue};

/// Every way a request can fail. Callers branch on the variant, never on the message.
///
/// Messages never contain credentials: request headers are not echoed anywhere.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AiError {
    /// The model or the provider's safety layer declined. Partial output may exist.
    Refusal,
    /// The caller cancelled.
    Aborted,
    /// Missing or rejected credentials (401/403, or no key where one is required).
    Auth { message: Phrase },
    /// 429 after the retries ran out.
    RateLimited {
        message: Phrase,
        retry_after_ms: Option<u64>,
    },
    /// Any other non-success HTTP status.
    Http { status: u16, message: Phrase },
    /// An error the provider reported inside an accepted stream (overloaded, etc).
    Provider { message: String },
    /// The provider sent something this adapter cannot read, or the stream ended early.
    Protocol { message: String },
    /// Connection-level failure.
    Transport { message: String },
    /// Bad catalog, unknown model or alias, unregistered api.
    Config { message: Phrase },
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said(Lang::En))
    }
}

impl std::error::Error for AiError {}

impl AiError {
    /// For the user; what the other side said of it stays in its own words.
    pub fn said(&self, lang: Lang) -> String {
        let t = &lang.model;
        match self {
            AiError::Refusal => t.refused.into(),
            AiError::Aborted => t.aborted.into(),
            AiError::Auth { message } => t.auth(&message.is(lang)),
            AiError::RateLimited { message, .. } => t.rate_limited(&message.is(lang)),
            AiError::Http { status, message } => t.http(status, &message.is(lang)),
            AiError::Provider { message } => t.provider(message),
            AiError::Protocol { message } => t.protocol(message),
            AiError::Transport { message } => t.transport(message),
            AiError::Config { message } => t.config(&message.is(lang)),
        }
    }

    /// Whether resending the same request may succeed.
    pub fn is_retryable(&self) -> bool {
        match self {
            AiError::RateLimited { .. } | AiError::Transport { .. } => true,
            AiError::Http { status, .. } => *status == 408 || *status >= 500,
            _ => false,
        }
    }

    /// Whether the provider refused the request because it is longer than the model can take. Each
    /// says it in words of its own; a limit on how much may be asked in a minute is another matter.
    pub fn is_too_long(&self) -> bool {
        // every word of a line, in any order: Anthropic, Bedrock, OpenAI and who speaks its api
        const SAID: [&[&str]; 14] = [
            &["prompt is too long"],
            &["input is too long"],
            &["exceed", "context limit"],
            &["exceed", "context window"],
            &["exceed", "context size"],
            &["exceed", "context length"],
            &["greater than the context length"],
            &["maximum context length"],
            &["maximum prompt length"],
            &["context_length_exceeded"],
            &["context_window_exceeded"],
            &["input token count", "exceeds"],
            &["reduce the length of the messages"],
            &["exceeded model token limit"],
        ];
        let message = match self {
            // the body itself is larger than the provider reads
            AiError::Http { status: 413, .. } => return true,
            AiError::Http { message, .. } => message.en().to_lowercase(),
            AiError::Provider { message } => message.to_lowercase(),
            _ => return false,
        };
        SAID.iter()
            .any(|all| all.iter().all(|w| message.contains(w)))
    }

    pub(crate) fn config(message: impl Into<Phrase>) -> Self {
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

/// What is wrong in `text`, a settings file a person wrote, and where. Any part of it may be a key
/// that landed in the wrong place, so nothing of the file is quoted, and neither is the parser's
/// message, which may quote it. Said is only what is known beforehand: the place, a name out of
/// `known` (the settings of the file, the words they take, and what its own checks say), and what
/// belongs there.
pub fn toml_flaw(text: &str, e: &toml::de::Error, known: &[&str]) -> String {
    let at = e.span().map(|span| span.start);
    let why = match DeTable::parse(text) {
        Err(_) => not_toml(e.message()).to_owned(),
        Ok(root) => {
            let field = at.and_then(|at| field_at(root.get_ref(), at));
            let field = field.and_then(|name| known.iter().find(|k| **k == name));
            misfit(e.message(), field.copied(), known)
        }
    };
    match at {
        Some(at) => format!("{}: {why}", place(text, at)),
        None => why,
    }
}

/// What the parser says of a file that is not TOML, where it is one of its fixed sentences.
fn not_toml(message: &str) -> &'static str {
    const SAID: &[(&str, &str)] = &[
        ("unclosed table", "a `[` has no `]`"),
        ("unclosed array table", "a `[[` has no `]]`"),
        ("unclosed array", "a list has no `]` at its end"),
        ("unclosed inline table", "a `{` has no `}`"),
        ("duplicate key", "this name is set twice"),
        (
            "string values must be quoted",
            "text needs quotes around it",
        ),
        ("missing value", "there is no value here"),
        ("missing value for key", "there is no value here"),
        ("key with no value", "there is no `=` here"),
        ("missing comma between array elements", "a comma is missing"),
        (
            "missing comma between key-value pairs",
            "a comma is missing",
        ),
        ("extra comma in inline table", "there is a comma too many"),
        (
            "invalid basic string",
            "the quotes around this text do not close",
        ),
        (
            "invalid literal string",
            "the quotes around this text do not close",
        ),
    ];
    let head = message.split(", expected ").next().unwrap_or(message);
    let said = SAID.iter().find(|(m, _)| *m == head);
    said.map_or("this is not TOML", |(_, plain)| plain)
}

/// What does not belong where it stands, `field` if its name is known.
fn misfit(message: &str, field: Option<&str>, known: &[&str]) -> String {
    let this = field.map_or_else(|| "this".to_owned(), |f| format!("`{f}`"));
    if known.contains(&message) {
        return format!("{this} {message}");
    }
    // what is expected comes last, after whatever the file has there
    let expected = message.rsplit_once(", expected ").map(|(_, last)| last);
    let names = expected.and_then(|list| {
        let quoted: Vec<&str> = list.split('`').skip(1).step_by(2).collect();
        let ours = !quoted.is_empty() && quoted.iter().all(|name| known.contains(name));
        ours.then(|| quoted.join(", "))
    });
    if message.starts_with("unknown field ") {
        return match names {
            Some(names) => format!("there is no such setting here; there are {names}"),
            None => "there is no such setting here".into(),
        };
    }
    let takes = match expected {
        _ if message.starts_with("unknown variant ") => names,
        Some("a string") => Some("text in quotes".into()),
        Some("a boolean") => Some("true or false".into()),
        Some("a sequence") => Some("a list in `[ ]`".into()),
        Some("a map") => Some("a table of names and values".into()),
        Some("u8" | "u16" | "u32" | "u64" | "usize") => Some("a whole number from 0 up".into()),
        Some("f32" | "f64") => Some("a number".into()),
        Some(one) if one.starts_with("struct ") => Some("a table of names and values".into()),
        _ => None,
    };
    match takes {
        Some(takes) => format!("{this} takes {takes}"),
        None => format!("the value of {this} does not fit"),
    }
}

/// The name set at `at`: that of the innermost pair whose name or value is there.
fn field_at<'a>(table: &'a DeTable<'_>, at: usize) -> Option<&'a str> {
    fn within<'a>(value: &'a Spanned<DeValue<'_>>, at: usize) -> Option<&'a str> {
        match value.get_ref() {
            DeValue::Table(table) => field_at(table, at),
            DeValue::Array(list) => list.iter().find_map(|value| within(value, at)),
            _ => None,
        }
    }
    table.iter().find_map(|(key, value)| {
        let here = key.span().contains(&at) || value.span().contains(&at);
        within(value, at).or_else(|| here.then_some(key.get_ref().as_ref()))
    })
}

/// `line 2, column 8`: where the byte at `at` stands, from 1.
pub(crate) fn place(text: &str, at: usize) -> String {
    let before = text.get(..at).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    format!("line {line}, column {column}")
}

#[cfg(test)]
mod tests {
    use super::AiError;

    #[test]
    fn a_request_that_is_too_long_is_told_from_one_that_came_too_soon() {
        let http = |status, message: &str| AiError::Http {
            status,
            message: message.into(),
        };
        for said in [
            "prompt is too long: 213462 tokens > 200000 maximum",
            "input length and `max_tokens` exceed context limit: 180000 + 32000 > 200000",
            "Input is too long for requested model.",
            "Your input exceeds the context window of this model. Please adjust your input and try again.",
            "This model's maximum context length is 128000 tokens. However, your messages resulted in 140000 tokens.",
            "The input token count (1196265) exceeds the maximum number of tokens allowed (1048575).",
            "the request exceeds the available context size, try increasing it",
        ] {
            assert!(http(400, said).is_too_long(), "{said}");
        }
        assert!(http(413, "").is_too_long());
        assert!(!http(400, "max_tokens: must be at least 1").is_too_long());
        assert!(!http(500, "overloaded").is_too_long());
        let soon = AiError::RateLimited {
            message: "Too many tokens, please wait before trying again.".into(),
            retry_after_ms: None,
        };
        assert!(!soon.is_too_long());
    }
}
