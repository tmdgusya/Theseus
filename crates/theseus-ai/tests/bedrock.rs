//! `bedrock-converse-stream` through a local server. The fixtures hold one event per line; the
//! server here frames them as AWS does, since `support`'s speaks only text.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use support::{Recorded, any_model, ask, collect, final_message, fixture, no_retries, run_tool};
use theseus_ai::{
    AiError, AssistantContent, AssistantMessage, Catalog, Client, Context, Keyring, Message, Model,
    Options, StopReason, StreamEvent, ThinkingLevel, ToolCall, ToolCallId, Usage,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// What the server does once the body is written.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Close,
    Wait,
}

/// Answers one request, and hands back what it was.
async fn serve(status: u16, body: Vec<u8>, then: Then) -> (String, Arc<Mutex<Vec<Recorded>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = log.clone();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = request(&mut socket).await;
        seen.lock().unwrap().push(request);
        let head = format!("HTTP/1.1 {status} Status\r\nconnection: close\r\n\r\n");
        socket.write_all(head.as_bytes()).await.unwrap();
        for piece in body.chunks(37) {
            socket.write_all(piece).await.unwrap();
            socket.flush().await.unwrap();
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        if then == Then::Wait {
            let _ = tokio::time::timeout(Duration::from_secs(10), socket.read(&mut [0])).await;
        }
    });
    (base_url, log)
}

async fn request(socket: &mut TcpStream) -> Recorded {
    let mut bytes = Vec::new();
    loop {
        let mut chunk = [0; 4096];
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(n > 0, "client closed early");
        bytes.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&bytes);
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        let headers: Vec<(String, String)> = head
            .lines()
            .filter_map(|line| line.split_once(": "))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        if let Ok(body) = serde_json::from_str(body) {
            return Recorded {
                path: head.split(' ').nth(1).unwrap().to_owned(),
                headers,
                body,
            };
        }
    }
}

/// A fixture in AWS's binary framing.
fn frames(name: &str) -> Vec<u8> {
    fixture("bedrock", name)
        .lines()
        .flat_map(|line| {
            let line: Value = serde_json::from_str(line).unwrap();
            frame(line["event"].as_str().unwrap(), &line["data"])
        })
        .collect()
}

fn frame(name: &str, data: &Value) -> Vec<u8> {
    let kind = if name.ends_with("Exception") {
        "exception"
    } else {
        "event"
    };
    let mut headers = Vec::new();
    for (key, value) in [
        (format!(":{kind}-type"), name),
        (":content-type".into(), "application/json"),
        (":message-type".into(), kind),
    ] {
        headers.push(key.len() as u8);
        headers.extend(key.as_bytes());
        headers.push(7);
        headers.extend((value.len() as u16).to_be_bytes());
        headers.extend(value.as_bytes());
    }
    let payload = data.to_string();
    let total = 16 + headers.len() + payload.len();
    let mut out = [
        (total as u32).to_be_bytes(),
        (headers.len() as u32).to_be_bytes(),
    ]
    .concat();
    out.extend(crc32(&out).to_be_bytes());
    out.extend(headers);
    out.extend(payload.as_bytes());
    out.extend(crc32(&out).to_be_bytes());
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 * (crc & 1))
        })
    })
}

const CLAUDE: &str = "us.anthropic.claude-opus-4-8";
const GPT: &str = "global.openai.gpt-6-sol";

/// A bundled Bedrock model, served from `base_url` and keyed with a bearer key.
fn model(base_url: &str, id: &str) -> Model {
    let user = format!(
        "[providers.amazon-bedrock]\nbase_url = \"{base_url}\"\napi_key = \"test-bedrock-key\""
    );
    let catalog = Catalog::load(&user).unwrap();
    catalog
        .resolve(&format!("amazon-bedrock/{id}"))
        .unwrap()
        .clone()
}

struct Exchange {
    events: Vec<StreamEvent>,
    request: Recorded,
}

async fn exchange(id: &str, body: Vec<u8>, context: &Context, options: &Options) -> Exchange {
    let (base_url, log) = serve(200, body, Then::Close).await;
    let events = collect(
        &support::client(),
        &model(&base_url, id),
        context,
        options,
        None,
    )
    .await;
    let request = log.lock().unwrap().remove(0);
    Exchange { events, request }
}

fn text(text: &str) -> AssistantContent {
    AssistantContent::Text {
        text: text.into(),
        opaque: None,
    }
}

fn call(id: &str, code: &str) -> AssistantContent {
    AssistantContent::ToolCall(ToolCall {
        id: ToolCallId(id.into()),
        name: "run".into(),
        arguments: json!({"code": code}),
        opaque: None,
    })
}

#[tokio::test]
async fn text_with_cached_tokens() {
    let options = Options {
        thinking: Some(ThinkingLevel::High),
        stop: vec!["END".into()],
        ..no_retries()
    };
    let Exchange { events, request } =
        exchange(CLAUDE, frames("text.jsonl"), &ask("Say hello."), &options).await;

    let deltas: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::TextDelta { delta, .. } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(deltas, ["Hello", ", wörld"]);
    let message = final_message(&events);
    assert_eq!(message.content, [text("Hello, wörld")]);
    assert_eq!(message.stop_reason, StopReason::Stop);
    let Usage {
        input,
        output,
        cache_read,
        cache_write,
        ref cost,
    } = message.usage;
    assert_eq!((input, output, cache_read, cache_write), (8, 5, 4, 2));
    let pricing = model("http://x", CLAUDE).pricing;
    assert_eq!(cost, &pricing.cost(&message.usage));
    assert!(cost.cache_write > 0.0);

    assert_eq!(
        request.path,
        "/model/us.anthropic.claude-opus-4-8/converse-stream"
    );
    assert_eq!(
        request.header("authorization"),
        Some("Bearer test-bedrock-key")
    );
    assert_eq!(
        request.header("accept"),
        Some("application/vnd.amazon.eventstream")
    );
    assert_eq!(request.header("x-amz-date"), None);
    let tool = run_tool();
    assert_eq!(
        request.body,
        json!({
            "messages": [{"role": "user", "content": [{"text": "Say hello."}]}],
            "system": [{"text": "You are terse."}],
            "toolConfig": {"tools": [{"toolSpec": {
                "name": tool.name, "description": tool.description, "inputSchema": {"json": tool.parameters},
            }}]},
            "inferenceConfig": {"maxTokens": 128000, "stopSequences": ["END"]},
            "additionalModelRequestFields": {
                "thinking": {
                    "type": "adaptive", "display": "summarized",
                    "block_binding": {"prefix_mismatch_behavior": "drop_block"},
                },
                "output_config": {"effort": "high"},
                "anthropic_beta": ["thinking-binding-controls-2026-08-01"],
            },
        })
    );
}

/// The turn in `fixture`, then the conversation that answers its tool call, if it made one.
async fn turn(id: &str, fixture: &str) -> (AssistantMessage, Context) {
    let mut context = ask("What is 1 + 1?");
    let got = exchange(id, frames(fixture), &context, &no_retries()).await;
    let message = final_message(&got.events).clone();
    context.messages.push(Message::Assistant(message.clone()));
    context.messages.push(match message.tool_calls().next() {
        Some(call) => Message::tool_result(call, "2", false),
        None => Message::user("go on"),
    });
    (message, context)
}

async fn sent(id: &str, context: &Context) -> Value {
    let got = exchange(id, frames("text.jsonl"), context, &no_retries()).await;
    got.request.body["messages"].clone()
}

#[tokio::test]
async fn signed_thinking_goes_back_to_the_model_that_made_it() {
    let (message, context) = turn(CLAUDE, "thinking_tool.jsonl").await;
    assert_eq!(message.stop_reason, StopReason::ToolUse);
    let signed = json!({"reasoningText": {"text": "Let me think.", "signature": "c2lnbmVk"}});
    assert_eq!(
        message.content,
        [
            AssistantContent::Thinking {
                text: "Let me think.".into(),
                opaque: Some(signed.clone()),
            },
            text("Computing."),
            call("tooluse_1", "1 + 1"),
        ]
    );

    let question = json!({"role": "user", "content": [{"text": "What is 1 + 1?"}]});
    let made =
        json!({"toolUse": {"toolUseId": "tooluse_1", "name": "run", "input": {"code": "1 + 1"}}});
    let result = json!({"role": "user", "content": [
        {"toolResult": {"toolUseId": "tooluse_1", "content": [{"text": "2"}], "status": "success"}},
    ]});
    assert_eq!(
        sent(CLAUDE, &context).await,
        json!([
            question,
            {"role": "assistant", "content": [{"reasoningContent": signed}, {"text": "Computing."}, made]},
            result,
        ])
    );
    assert_eq!(
        sent(GPT, &context).await,
        json!([
            question,
            {"role": "assistant", "content": [
                {"text": "<thinking>\nLet me think.\n</thinking>"}, {"text": "Computing."}, made,
            ]},
            result,
        ])
    );
}

#[tokio::test]
async fn encrypted_reasoning_is_joined_and_sent_back() {
    let (message, context) = turn(GPT, "redacted.jsonl").await;
    // "rsn_" and "5Z", each its own base64.
    let opaque = json!({"redactedContent": "cnNuXzVa"});
    assert_eq!(
        message.content,
        [
            AssistantContent::Thinking {
                text: String::new(),
                opaque: Some(opaque.clone()),
            },
            text("done"),
        ]
    );
    assert_eq!(
        sent(GPT, &context).await[1]["content"],
        json!([{"reasoningContent": opaque}, {"text": "done"}])
    );
    assert_eq!(
        sent(CLAUDE, &context).await[1]["content"],
        json!([{"text": "done"}])
    );
}

#[tokio::test]
async fn parallel_tool_calls_share_one_answer() {
    let (message, mut context) = turn(CLAUDE, "parallel_tool_calls.jsonl").await;
    assert_eq!(
        message.content,
        [call("tooluse_a", "1"), call("tooluse_b", "2")]
    );
    let second = message.tool_calls().nth(1).unwrap();
    context
        .messages
        .push(Message::tool_result(second, "boom", true));
    assert_eq!(
        sent(CLAUDE, &context).await[2],
        json!({"role": "user", "content": [
            {"toolResult": {"toolUseId": "tooluse_a", "content": [{"text": "2"}], "status": "success"}},
            {"toolResult": {"toolUseId": "tooluse_b", "content": [{"text": "boom"}], "status": "error"}},
        ]})
    );
}

#[tokio::test]
async fn turns_that_fail_keep_what_arrived() {
    let overloaded = AiError::Provider {
        message: "service unavailable: Overloaded".into(),
    };
    let throttled = [
        frames("abort.jsonl"),
        frame("throttlingException", &json!({"message": "slow down"})),
    ]
    .concat();
    let mut damaged = frames("stream_error.jsonl");
    let last = damaged.len() - 1;
    damaged[last] ^= 1;
    let whole = frames("text.jsonl");
    let cases = [
        (
            frames("refusal.jsonl"),
            "I can't help with that.",
            AiError::Refusal,
        ),
        (frames("stream_error.jsonl"), "Partial", overloaded),
        (
            throttled,
            "Hel",
            AiError::RateLimited {
                message: "slow down".into(),
                retry_after_ms: None,
            },
        ),
        (
            damaged,
            "Partial",
            AiError::Protocol {
                message: "damaged event stream: bad message checksum".into(),
            },
        ),
        (
            frames("abort.jsonl"),
            "Hel",
            AiError::Protocol {
                message: "stream ended before messageStop".into(),
            },
        ),
        // Cut inside the first event: nothing arrived.
        (
            whole[..40].to_vec(),
            "",
            AiError::Protocol {
                message: "stream ended before messageStop".into(),
            },
        ),
    ];
    for (body, partial, expected) in cases {
        let got = exchange(CLAUDE, body, &ask("Go."), &no_retries()).await;
        let Some(StreamEvent::Error { error, partial: p }) = got.events.last() else {
            panic!("{expected:?}: {:?}", got.events)
        };
        assert_eq!((error, p.text().as_str()), (&expected, partial));
    }
}

#[tokio::test]
async fn cancelling_keeps_the_partial_text() {
    let (base_url, _) = serve(200, frames("abort.jsonl"), Then::Wait).await;
    let model = model(&base_url, CLAUDE);
    let mut events = collect(
        &support::client(),
        &model,
        &ask("Go."),
        &no_retries(),
        Some(3),
    )
    .await;
    let Some(StreamEvent::Error { error, partial }) = events.pop() else {
        panic!("{events:?}")
    };
    assert_eq!((error, partial.text()), (AiError::Aborted, "Hel".into()));
    assert_ne!(partial.model, any_model());
}

#[tokio::test]
async fn aws_keys_sign_the_request_and_never_show_in_an_error() {
    const TOKEN: &str = "session/token+with=signs";
    let keyring = Keyring::with_env(|name| {
        let value = match name {
            "AWS_ACCESS_KEY_ID" => "AKIDEXAMPLE",
            "AWS_SECRET_ACCESS_KEY" => "secret-example",
            "AWS_SESSION_TOKEN" => TOKEN,
            "AWS_REGION" => "eu-west-1",
            _ => return None,
        };
        Some(value.to_owned())
    });
    // AWS answers a bad signature with the text it expected to be signed.
    let body = json!({"message": format!("The Canonical String should have been x-amz-security-token:{TOKEN}")});
    let (base_url, log) = serve(403, body.to_string().into_bytes(), Then::Close).await;
    let user = format!("[providers.amazon-bedrock]\nbase_url = \"{base_url}\"");
    let catalog = Catalog::load(&user).unwrap();
    let model = catalog
        .resolve("amazon-bedrock/anthropic.claude-haiku-4-5-20251001-v1:0")
        .unwrap();
    let client = Client::with_keyring(Arc::new(keyring));
    let events = collect(&client, model, &ask("Go."), &no_retries(), None).await;

    let [StreamEvent::Error { error, .. }] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert!(matches!(error, AiError::Auth { .. }), "{error:?}");
    let shown = format!("{events:?}");
    assert!(shown.contains("Canonical String"), "{shown}");
    for secret in [TOKEN, "secret-example"] {
        assert!(!shown.contains(secret), "{shown}");
    }

    let request = log.lock().unwrap().remove(0);
    assert_eq!(
        request.path,
        "/model/anthropic.claude-haiku-4-5-20251001-v1%3A0/converse-stream"
    );
    assert_eq!(request.header("x-amz-security-token"), Some(TOKEN));
    let date = &request.header("x-amz-date").unwrap()[..8];
    let authorization = request.header("authorization").unwrap();
    let expected = format!(
        "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/{date}/eu-west-1/bedrock/aws4_request, SignedHeaders=accept;content-type;host;x-amz-date;x-amz-security-token, Signature="
    );
    assert!(authorization.starts_with(&expected), "{authorization}");
}
