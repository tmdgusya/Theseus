//! Test support: a local HTTP server that replays canned responses and records requests,
//! a catalog pointing the adapters at it, and event normalization for comparisons.

#![allow(dead_code)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::Value;
use theseus_ai::{
    ApiId, AssistantContent, AssistantMessage, CancellationToken, Catalog, Client, Context, Cost,
    Keyring, Message, Model, ModelRef, Options, ProviderId, StreamEvent, ToolSpec, Usage,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub enum Reply {
    /// 200 with an SSE body, written in pieces, then the connection closes.
    Stream(String),
    /// 200, the body so far, then silence until the client hangs up.
    Hang(String),
    Status {
        code: u16,
        headers: Vec<(&'static str, &'static str)>,
        body: String,
    },
}

#[derive(Clone, Debug)]
pub struct Recorded {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub struct Server {
    pub base_url: String,
    recorded: Arc<Mutex<Vec<Recorded>>>,
}

impl Server {
    /// Serves `replies` in order, one per connection.
    pub async fn start(replies: Vec<Reply>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let log = recorded.clone();
        tokio::spawn(async move {
            for reply in replies {
                let Ok((socket, _)) = listener.accept().await else {
                    return;
                };
                let log = log.clone();
                tokio::spawn(async move { serve(socket, reply, log).await });
            }
        });
        Server { base_url, recorded }
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.recorded.lock().unwrap().clone()
    }
}

async fn serve(mut socket: TcpStream, reply: Reply, log: Arc<Mutex<Vec<Recorded>>>) {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(n > 0, "client closed before sending headers");
        buffer.extend_from_slice(&chunk[..n]);
        if let Some(at) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = head.lines();
    let path = lines.next().unwrap().split(' ').nth(1).unwrap().to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
        .map(|(_, value)| value.parse().unwrap())
        .unwrap_or(0);
    let mut body = buffer[header_end + 4..].to_vec();
    while body.len() < length {
        let n = socket.read(&mut chunk).await.unwrap();
        body.extend_from_slice(&chunk[..n]);
    }
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    log.lock().unwrap().push(Recorded {
        path,
        headers,
        body,
    });

    match reply {
        Reply::Stream(sse) => {
            write_sse(&mut socket, &sse).await;
            let _ = socket.shutdown().await;
        }
        Reply::Hang(sse) => {
            write_sse(&mut socket, &sse).await;
            let _ = tokio::time::timeout(Duration::from_secs(10), socket.read(&mut chunk)).await;
        }
        Reply::Status {
            code,
            headers,
            body,
        } => {
            let mut head = format!(
                "HTTP/1.1 {code} Status\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
                body.len()
            );
            for (name, value) in headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str("\r\n");
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(body.as_bytes()).await.unwrap();
            let _ = socket.shutdown().await;
        }
    }
}

/// Writes the body event by event, each event split mid-line, so the client's SSE framing
/// sees partial lines.
async fn write_sse(socket: &mut TcpStream, sse: &str) {
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
    socket.write_all(head.as_bytes()).await.unwrap();
    for event in sse.split_inclusive("\n\n") {
        let middle = event
            .char_indices()
            .nth(event.chars().count() / 2)
            .map_or(0, |(at, _)| at);
        for piece in [&event[..middle], &event[middle..]] {
            socket.write_all(piece.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
}

pub fn fixture(api: &str, name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(api)
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The three test models, the HTTP ones pointed at `base_url`, all with the same prices.
pub fn catalog(base_url: &str) -> Catalog {
    let models = r#"
        context_window = 200000
        max_output = 8192
        thinking = ["low", "medium", "high"]
        pricing = { input = 3.0, output = 15.0, cache_read = 0.3, cache_write = 3.75 }
    "#;
    let toml = format!(
        r#"
        [providers.anthropic-test]
        api = "anthropic-messages"
        base_url = "{base_url}"
        api_key = "test-anthropic-key"
        [providers.anthropic-test.models.claude-test]
        {models}

        [providers.openai-test]
        api = "openai-completions"
        base_url = "{base_url}/v1"
        api_key = "test-openai-key"
        [providers.openai-test.models.gpt-test]
        {models}

        [providers.mock]
        api = "mock"
        base_url = "unused"
        [providers.mock.models.mock]
        {models}

        [aliases]
        anthropic = "anthropic-test/claude-test"
        openai = "openai-test/gpt-test"
        mock = "mock/mock"
        "#
    );
    Catalog::from_toml(&[&toml]).unwrap()
}

pub fn model(base_url: &str, alias: &str) -> Model {
    catalog(base_url).resolve(alias).unwrap().clone()
}

pub fn run_tool() -> ToolSpec {
    ToolSpec {
        name: "run".into(),
        description: "Run a script and return its result.".into(),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {"code": {"type": "string"}},
            "required": ["code"],
        }),
    }
}

pub fn ask(question: &str) -> Context {
    Context {
        system: "You are terse.".into(),
        messages: vec![Message::user(question)],
        tools: vec![run_tool()],
    }
}

/// A client that reads neither this machine's environment nor its stored credentials.
pub fn client() -> Client {
    Client::with_keyring(Arc::new(Keyring::with_env(|_| None)))
}

pub fn no_retries() -> Options {
    Options {
        max_retries: Some(0),
        ..Options::default()
    }
}

/// Streams to the end. Cancels the request once `cancel_after` events have arrived.
pub async fn collect(
    client: &Client,
    model: &Model,
    context: &Context,
    options: &Options,
    cancel_after: Option<usize>,
) -> Vec<StreamEvent> {
    let cancel = CancellationToken::new();
    let mut stream = client.stream(model, context, options, cancel.clone());
    let mut events = Vec::new();
    while let Some(event) = tokio::time::timeout(Duration::from_secs(10), stream.next())
        .await
        .expect("stream stalled")
    {
        events.push(event);
        if Some(events.len()) == cancel_after {
            cancel.cancel();
        }
    }
    events
}

pub fn final_message(events: &[StreamEvent]) -> &AssistantMessage {
    match events.last() {
        Some(StreamEvent::Done { message })
        | Some(StreamEvent::Error {
            partial: message, ..
        }) => message,
        other => panic!("stream did not end with Done or Error: {other:?}"),
    }
}

/// The placeholder `ModelRef` expected messages carry after normalization.
pub fn any_model() -> ModelRef {
    ModelRef {
        provider: ProviderId(String::new()),
        api: ApiId::new(""),
        id: String::new(),
    }
}

/// Erases what legitimately differs between apis for the same turn: which model produced
/// it, the provider's response id, api-specific thinking data, and computed cost (checked
/// on its own). Error partials also drop usage: openai-completions reports usage only at
/// the end of a stream, anthropic-messages at the start.
pub fn normalize(event: StreamEvent) -> StreamEvent {
    match event {
        StreamEvent::Done { message } => StreamEvent::Done {
            message: normalize_message(message),
        },
        StreamEvent::Error { error, partial } => {
            let mut partial = normalize_message(partial);
            partial.usage = Usage::default();
            StreamEvent::Error { error, partial }
        }
        event => event,
    }
}

fn normalize_message(mut message: AssistantMessage) -> AssistantMessage {
    message.model = any_model();
    message.response_id = None;
    message.usage.cost = Cost::default();
    for block in &mut message.content {
        if let AssistantContent::Thinking { opaque, .. } = block {
            *opaque = None;
        }
    }
    message
}
