//! What the HTTP adapters share: the event stream wrapper, framing, the retrying POST,
//! and the read loop that feeds wire events to an adapter's parser.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};
use std::time::Duration;

use futures_core::Stream;
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_util::sync::CancellationToken;

use crate::auth::{Access, Credential};
use crate::aws_event_stream::AwsEventStream;
use crate::error::AiError;
use crate::event::{Assembler, EventStream, Finish, StreamEvent};
use crate::model::Model;

/// An event stream that runs its producer inside `poll_next`: no spawned task, and
/// dropping the stream drops the request.
struct Driven {
    producer: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
    events: UnboundedReceiver<StreamEvent>,
}

impl Stream for Driven {
    type Item = StreamEvent;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Option<StreamEvent>> {
        if let Some(producer) = self.producer.as_mut()
            && producer.as_mut().poll(cx).is_ready()
        {
            self.producer = None;
        }
        self.events.poll_recv(cx)
    }
}

pub(crate) fn driven<F, Fut>(produce: F) -> EventStream
where
    F: FnOnce(UnboundedSender<StreamEvent>) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let (tx, events) = unbounded_channel();
    Box::pin(Driven {
        producer: Some(Box::pin(produce(tx))),
        events,
    })
}

/// A stream holding a single `Error`: the request never reached the provider.
pub(crate) fn rejected(model: &Model, error: AiError) -> EventStream {
    let model = model.clone();
    driven(move |tx| async move { Assembler::new(&model, tx, Vec::new()).fail(error) })
}

#[derive(Debug, PartialEq)]
pub(crate) struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

/// Server-sent-events framing. Bytes are buffered until a full line arrives, so events
/// split across network reads (or mid UTF-8 sequence) decode correctly.
#[derive(Default)]
pub(crate) struct SseDecoder {
    buffer: Vec<u8>,
    event: Option<String>,
    data: Option<String>,
}

impl SseDecoder {
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        let mut consumed = 0;
        while let Some(newline) = self.buffer[consumed..]
            .iter()
            .position(|&byte| byte == b'\n')
        {
            let raw = &self.buffer[consumed..consumed + newline];
            let line = String::from_utf8_lossy(raw.strip_suffix(b"\r").unwrap_or(raw)).into_owned();
            consumed += newline + 1;
            self.line(&line, &mut events);
        }
        self.buffer.drain(..consumed);
        events
    }

    fn line(&mut self, line: &str, events: &mut Vec<SseEvent>) {
        if line.is_empty() {
            let event = self.event.take();
            if let Some(data) = self.data.take() {
                events.push(SseEvent { event, data });
            }
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_owned()),
            "data" => match &mut self.data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.data = Some(value.to_owned()),
            },
            _ => {}
        }
    }
}

/// How a reply's bytes are cut into events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Framing {
    Sse,
    AwsEventStream,
}

enum Decoder {
    Sse(SseDecoder),
    AwsEventStream(AwsEventStream),
}

impl Decoder {
    fn new(framing: Framing) -> Decoder {
        match framing {
            Framing::Sse => Decoder::Sse(SseDecoder::default()),
            Framing::AwsEventStream => Decoder::AwsEventStream(AwsEventStream::default()),
        }
    }

    fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, AiError> {
        match self {
            Decoder::Sse(sse) => Ok(sse.push(chunk)),
            Decoder::AwsEventStream(aws) => aws.push(chunk),
        }
    }
}

/// An adapter's reading of its wire format.
pub(crate) trait Wire: Send + 'static {
    fn on_event(&mut self, event: SseEvent, asm: &mut Assembler)
    -> Result<Option<Finish>, AiError>;
    /// The body ended without the protocol's end marker.
    fn on_eof(&mut self, asm: &mut Assembler) -> Result<Finish, AiError>;
}

pub(crate) struct HttpCall {
    pub url: String,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl HttpCall {
    /// A JSON POST to `path` under the base URL. An API key goes out as `key` puts it, an OAuth
    /// token always as a bearer; both are marked sensitive so they never show in `Debug` output.
    /// AWS keys sign the finished call, so that adapter does it itself.
    pub(crate) fn new(
        access: &Access,
        path: &str,
        key: fn(&str) -> (&'static str, String),
        defaults: &[(&'static str, String)],
        body: &Value,
    ) -> Result<Self, AiError> {
        let mut headers = HeaderMap::new();
        headers.insert(
            reqwest::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        headers.insert(
            reqwest::header::ACCEPT,
            HeaderValue::from_static("text/event-stream"),
        );
        let configured = access
            .headers
            .iter()
            .map(|(name, value)| (name.as_str(), value));
        let defaults = defaults.iter().map(|(name, value)| (*name, value));
        for (name, value) in defaults.chain(configured) {
            let name = HeaderName::try_from(name)
                .map_err(|_| AiError::config(format!("invalid header name {name}")))?;
            let value = HeaderValue::try_from(value)
                .map_err(|_| AiError::config(format!("invalid value for header {name}")))?;
            headers.insert(name, value);
        }
        let auth = match &access.credential {
            Credential::Key(secret) => Some(key(secret.expose())),
            Credential::Bearer(secret) => Some(bearer(secret.expose())),
            Credential::None | Credential::Aws { .. } => None,
        };
        if let Some((name, value)) = auth {
            let mut value = HeaderValue::try_from(value)
                .map_err(|_| AiError::config("api key is not a valid header value"))?;
            value.set_sensitive(true);
            headers.insert(name, value);
        }
        Ok(HttpCall {
            url: format!("{}{path}", access.base_url.trim_end_matches('/')),
            headers,
            body: serde_json::to_vec(body)
                .map_err(|e| AiError::config(format!("request body: {e}")))?,
        })
    }
}

/// An API key sent as a bearer token.
pub(crate) fn bearer(key: &str) -> (&'static str, String) {
    ("authorization", format!("Bearer {key}"))
}

pub(crate) const DEFAULT_MAX_RETRIES: u32 = 2;
const BASE_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(30);

/// POSTs, retrying 429, 5xx and connection failures with exponential backoff that honors
/// `retry-after`. Only the request is retried, never a stream that already produced events.
async fn send(
    http: &reqwest::Client,
    call: &HttpCall,
    max_retries: u32,
    cancel: &CancellationToken,
) -> Result<reqwest::Response, AiError> {
    let mut attempt = 0;
    loop {
        let request = http
            .post(&call.url)
            .headers(call.headers.clone())
            .body(call.body.clone())
            .send();
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(AiError::Aborted),
            result = request => result,
        };
        let (error, retry_after) = match result {
            Ok(response) if response.status().is_success() => return Ok(response),
            Ok(response) => {
                let status = response.status().as_u16();
                let retry_after = retry_after(response.headers());
                let body = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(AiError::Aborted),
                    body = response.text() => body.unwrap_or_default(),
                };
                let body = redacted(body, &call.headers);
                (status_error(status, &body, retry_after), retry_after)
            }
            Err(error) => (
                AiError::Transport {
                    message: error.without_url().to_string(),
                },
                None,
            ),
        };
        if attempt >= max_retries || !error.is_retryable() {
            return Err(error);
        }
        let delay = retry_after
            .unwrap_or_else(|| BASE_DELAY.saturating_mul(2u32.saturating_pow(attempt)))
            .min(MAX_DELAY);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(AiError::Aborted),
            _ = tokio::time::sleep(delay) => {}
        }
        attempt += 1;
    }
}

/// An error body without the credentials the request carried. Providers do echo them: OpenAI names
/// the wrong key, and AWS spells out the string it expected to be signed, session token included.
fn redacted(mut body: String, sent: &HeaderMap) -> String {
    for value in sent.values().filter(|value| value.is_sensitive()) {
        let text = value.to_str().unwrap_or_default();
        let secret = text.strip_prefix("Bearer ").unwrap_or(text);
        // Shorter than any real key: replacing it would only garble the message.
        if secret.len() >= 8 {
            body = body.replace(secret, "***");
        }
    }
    body
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let header = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<f64>().ok();
    header("retry-after-ms")
        .map(|ms| Duration::from_secs_f64(ms.max(0.0) / 1000.0))
        .or_else(|| header("retry-after").map(|secs| Duration::from_secs_f64(secs.max(0.0))))
}

fn status_error(status: u16, body: &str, retry_after: Option<Duration>) -> AiError {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| body.chars().take(500).collect::<String>())
        .into();
    match status {
        401 | 403 => AiError::Auth { message },
        429 => AiError::RateLimited {
            message,
            retry_after_ms: retry_after.map(|d| d.as_millis() as u64),
        },
        status => AiError::Http { status, message },
    }
}

/// Sends the request and feeds the response through `wire` into `asm`, to its end.
pub(crate) async fn read(
    http: reqwest::Client,
    call: HttpCall,
    framing: Framing,
    mut wire: impl Wire,
    mut asm: Assembler,
    max_retries: u32,
    cancel: CancellationToken,
) {
    let response = match send(&http, &call, max_retries, &cancel).await {
        Ok(response) => response,
        Err(error) => return asm.fail(error),
    };
    asm.start();
    let mut body = response.bytes_stream();
    let mut decoder = Decoder::new(framing);
    loop {
        let chunk = tokio::select! {
            biased;
            _ = cancel.cancelled() => return asm.fail(AiError::Aborted),
            chunk = body.next() => chunk,
        };
        let bytes = match chunk {
            Some(Ok(bytes)) => bytes,
            Some(Err(error)) => {
                return asm.fail(AiError::Transport {
                    message: error.without_url().to_string(),
                });
            }
            None => {
                return match wire.on_eof(&mut asm) {
                    Ok(finish) => asm.finish(finish),
                    Err(error) => asm.fail(error),
                };
            }
        };
        let events = match decoder.push(&bytes) {
            Ok(events) => events,
            Err(error) => return asm.fail(error),
        };
        for event in events {
            match wire.on_event(event, &mut asm) {
                Ok(None) => {}
                Ok(Some(finish)) => return asm.finish(finish),
                Err(error) => return asm.fail(error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_frames_survive_arbitrary_splits() {
        let wire = "event: a\r\ndata: {\"x\":\r\ndata: 1}\r\n\r\n: comment\n\ndata: héllo\n\ndata: [DONE]\n\n".as_bytes();
        let expected = vec![
            SseEvent {
                event: Some("a".into()),
                data: "{\"x\":\n1}".into(),
            },
            SseEvent {
                event: None,
                data: "héllo".into(),
            },
            SseEvent {
                event: None,
                data: "[DONE]".into(),
            },
        ];
        for split in 1..wire.len() {
            let mut decoder = SseDecoder::default();
            let mut events = decoder.push(&wire[..split]);
            events.extend(decoder.push(&wire[split..]));
            assert_eq!(events, expected, "split at {split}");
        }
    }

    #[test]
    fn an_echoed_credential_is_cut_from_the_error() {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("authorization", "Bearer sk-secret-1"),
            ("x-token", "tok/en+2="),
        ] {
            let mut value = HeaderValue::from_static(value);
            value.set_sensitive(true);
            headers.insert(name, value);
        }
        headers.insert("accept", HeaderValue::from_static("text/event-stream"));
        assert_eq!(
            redacted("sk-secret-1, tok/en+2=, text/event-stream".into(), &headers),
            "***, ***, text/event-stream"
        );
    }

    #[test]
    fn statuses_map_to_typed_errors() {
        let body = r#"{"type":"error","error":{"type":"rate_limit_error","message":"slow down"}}"#;
        assert_eq!(
            status_error(429, body, Some(Duration::from_millis(1500))),
            AiError::RateLimited {
                message: "slow down".into(),
                retry_after_ms: Some(1500)
            }
        );
        assert!(matches!(
            status_error(401, "nope", None),
            AiError::Auth { .. }
        ));
        assert_eq!(
            status_error(529, "{}", None),
            AiError::Http {
                status: 529,
                message: "{}".into()
            }
        );
        assert!(status_error(529, "", None).is_retryable());
        assert!(!status_error(400, "", None).is_retryable());
    }
}
