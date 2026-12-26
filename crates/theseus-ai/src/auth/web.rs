//! Calls to a provider's sign-in endpoints.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use reqwest::Url;
use serde_json::Value;
use theseus_lang::Phrase;

use crate::error::AiError;

const REQUEST_LIMIT: Duration = Duration::from_secs(30);

/// Fields whose values may be repeated in a message. Every other value sent is held back.
const PUBLIC: [&str; 6] = [
    "client_id",
    "code_challenge_method",
    "grant_type",
    "redirect_uri",
    "referrer",
    "scope",
];

#[derive(Clone)]
pub(super) struct Web {
    http: reqwest::Client,
    /// Origins that are reached somewhere else: a test's local server.
    instead: Arc<BTreeMap<String, String>>,
}

pub(super) enum Body<'a> {
    /// A GET.
    None,
    Form(&'a [(&'a str, &'a str)]),
    Json(Value),
}

pub(super) struct Reply {
    pub status: u16,
    /// `Null` if the reply was no JSON.
    pub body: Value,
    /// What was sent and must not be repeated in a message.
    sent: Vec<String>,
    pub nonce: Option<String>,
    /// The server's clock, Unix seconds.
    pub date: Option<u64>,
}

impl Web {
    pub(super) fn new() -> Web {
        Web {
            // A redirect would carry a refresh token to a host nobody checked.
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(REQUEST_LIMIT)
                .build()
                .expect("the TLS backend initializes"),
            instead: Arc::default(),
        }
    }

    pub(super) fn reach(&mut self, origin: &str, instead: &str) {
        Arc::make_mut(&mut self.instead).insert(origin.to_owned(), instead.to_owned());
    }

    pub(super) async fn call(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: Body<'_>,
    ) -> Result<Reply, AiError> {
        let url = trusted(url)
            .ok_or_else(|| AiError::config(format!("sign-in: {url} is not an https address")))?;
        let real = url.origin().ascii_serialization();
        let target = match self.instead.get(&real) {
            Some(instead) => url.as_str().replacen(&real, instead, 1),
            None => url.to_string(),
        };
        let mut sent: Vec<String> = Vec::new();
        let mut request = match &body {
            Body::None => self.http.get(target),
            Body::Form(fields) => {
                let private = fields.iter().filter(|(name, _)| !PUBLIC.contains(name));
                sent.extend(private.map(|(_, value)| (*value).to_owned()));
                self.http.post(target).form(fields)
            }
            Body::Json(value) => {
                let fields = value.as_object().into_iter().flatten();
                let private = fields.filter(|(name, _)| !PUBLIC.contains(&name.as_str()));
                sent.extend(private.filter_map(|(_, value)| Some(value.as_str()?.to_owned())));
                self.http
                    .post(target)
                    .header("content-type", "application/json")
                    .body(value.to_string())
            }
        }
        .header("accept", "application/json");
        for (name, value) in headers {
            if let Some(token) = value.strip_prefix("Bearer ") {
                sent.push(token.to_owned());
            }
            request = request.header(*name, *value);
        }
        sent.retain(|value| !value.is_empty());
        let broken = |e: reqwest::Error| AiError::Transport {
            message: format!("{real}: {}", e.without_url()),
        };
        let response = request.send().await.map_err(broken)?;
        let header = |name: &str| {
            let value = response.headers().get(name)?.to_str().ok()?;
            Some(value.to_owned())
        };
        let (nonce, date) = (
            header("dpop-nonce"),
            header("date").and_then(|date| unix_time(&date)),
        );
        let status = response.status().as_u16();
        let text = response.text().await.map_err(broken)?;
        Ok(Reply {
            status,
            body: serde_json::from_str(&text).unwrap_or(Value::Null),
            sent,
            nonce,
            date,
        })
    }
}

impl Reply {
    pub(super) fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// A field that holds text.
    pub(super) fn text(&self, field: &str) -> Option<&str> {
        self.body[field].as_str().filter(|text| !text.is_empty())
    }

    pub(super) fn error(&self) -> &str {
        self.text("error").unwrap_or_default()
    }

    /// A field the reply must have. The error names the field and quotes nothing.
    pub(super) fn need(&self, field: &str) -> Result<&str, AiError> {
        self.text(field)
            .ok_or_else(|| AiError::protocol(format!("sign-in: the reply has no {field}")))
    }

    /// Why this reply is a failure. A rejection (`Auth`) means signing in again; anything else may
    /// pass. Only the reply's own error fields are quoted.
    pub(super) fn failure(&self, what: &Phrase) -> AiError {
        let details = [
            self.text("error"),
            self.text("error_description"),
            self.body["error"]["message"].as_str(),
            self.text("message"),
            self.text("detail"),
        ];
        let mut said = format!(": http {}", self.status);
        for detail in details.into_iter().flatten() {
            let mut detail: String = detail.to_owned();
            for value in &self.sent {
                detail = detail.replace(value.as_str(), "***");
            }
            said.push_str(": ");
            said.extend(detail.chars().take(300).filter(|c| !c.is_control()));
        }
        let message = Phrase::with(|lang| what.is(lang).to_owned() + &said);
        match self.status {
            // GitHub reports a declined sign-in with a 200.
            200..=299 | 400 | 401 | 403 => AiError::Auth { message },
            429 => AiError::RateLimited {
                message,
                retry_after_ms: None,
            },
            status => AiError::Http { status, message },
        }
    }
}

/// `text` as an address that may be called or opened in a browser: https, or this machine. Parsing
/// also escapes control characters, so it can be printed.
pub(super) fn trusted(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    (url.scheme() == "https" || (url.scheme() == "http" && local)).then_some(url)
}

/// `Sun, 06 Nov 1994 08:49:37 GMT` in Unix seconds.
fn unix_time(date: &str) -> Option<u64> {
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let mut parts = date.split_once(", ")?.1.split(' ');
    let day: u64 = parts.next()?.parse().ok()?;
    let month = MONTHS.find(parts.next()?)? as u64 / 3 + 1;
    let year: u64 = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':').map(|n| n.parse::<u64>().ok());
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    // Days since 1970, counting years from March so that a leap day comes last.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year.checked_sub(1)?, month + 9)
    };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day;
    Some(days.checked_sub(719_469)? * 86_400 + hour * 3600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_dates_are_read() {
        for (date, seconds) in [
            ("Thu, 01 Jan 1970 00:00:00 GMT", 0),
            ("Sun, 06 Nov 1994 08:49:37 GMT", 784_111_777),
            ("Thu, 29 Feb 2024 12:00:00 GMT", 1_709_208_000),
            ("Wed, 25 Nov 2026 12:00:00 GMT", 1_795_608_000),
        ] {
            assert_eq!(unix_time(date), Some(seconds), "{date}");
        }
        assert_eq!(unix_time("yesterday"), None);
    }

    #[test]
    fn only_https_and_this_machine_are_trusted() {
        for good in [
            "https://a.example/x",
            "http://localhost:1/x",
            "http://127.0.0.1/",
        ] {
            assert!(trusted(good).is_some(), "{good}");
        }
        for bad in [
            "http://a.example",
            "file:///etc/passwd",
            "javascript:1",
            "x",
        ] {
            assert!(trusted(bad).is_none(), "{bad}");
        }
    }
}
