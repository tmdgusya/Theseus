//! `pi-messages`, the Radius gateway's protocol, through a local server.

mod support;

use serde_json::{Value, json};
use support::{
    Recorded, Reply, Server, ask, collect, final_message, fixture, no_retries, run_tool,
};
use theseus_ai::{
    AiError, AssistantContent, AssistantMessage, Catalog, Client, Context, Message, Model, Options,
    StopReason, StreamEvent, ThinkingLevel, ToolCall, ToolCallId,
};

const CLAUDE: &str = "claude-opus-5-5";
const GPT: &str = "gpt-6-sol";

fn model(base_url: &str, id: &str) -> Model {
    let user =
        format!("[providers.radius]\nbase_url = \"{base_url}/v1\"\napi_key = \"test-radius-key\"");
    let catalog = Catalog::load(&user).unwrap();
    catalog.resolve(&format!("radius/{id}")).unwrap().clone()
}

async fn exchange(
    id: &str,
    reply: Reply,
    context: &Context,
    options: &Options,
    cancel_after: Option<usize>,
) -> (Vec<StreamEvent>, Recorded) {
    let server = Server::start(vec![reply]).await;
    let model = model(&server.base_url, id);
    let events = collect(&Client::new(), &model, context, options, cancel_after).await;
    (events, server.requests().remove(0))
}

fn stream(name: &str) -> Reply {
    Reply::Stream(fixture("pi_messages", name))
}

fn call(id: &str, code: &str, opaque: Option<Value>) -> AssistantContent {
    AssistantContent::ToolCall(ToolCall {
        id: ToolCallId(id.into()),
        name: "run".into(),
        arguments: json!({"code": code}),
        opaque,
    })
}

#[tokio::test]
async fn text_with_cached_tokens() {
    let options = Options {
        thinking: Some(ThinkingLevel::High),
        max_output: Some(500),
        stop: vec!["END".into()],
        session: Some("session-1".into()),
        ..no_retries()
    };
    let (events, request) = exchange(
        CLAUDE,
        stream("text.sse"),
        &ask("Say hello."),
        &options,
        None,
    )
    .await;

    let warnings = events
        .iter()
        .filter(|event| matches!(event, StreamEvent::Warning { .. }))
        .count();
    assert_eq!(warnings, 1, "stop strings are reported: {events:?}");
    let message = final_message(&events);
    // The end event carried "ld", which no delta had.
    assert_eq!(message.text(), "Hello, wörld");
    assert_eq!(message.stop_reason, StopReason::Stop);
    assert_eq!(message.response_id.as_deref(), Some("resp_1"));
    let usage = &message.usage;
    assert_eq!(
        (
            usage.input,
            usage.output,
            usage.cache_read,
            usage.cache_write
        ),
        (8, 5, 4, 2)
    );
    assert!(usage.cost.total > 0.0);

    assert_eq!(request.path, "/v1/messages");
    assert_eq!(
        request.header("authorization"),
        Some("Bearer test-radius-key")
    );
    let tool = run_tool();
    assert_eq!(
        request.body,
        json!({
            "model": CLAUDE,
            "context": {"messages": [
                {"role": "system", "content": "You are terse.", "timestamp": 0, "toolsAdded": [
                    {"name": tool.name, "description": tool.description, "parameters": tool.parameters},
                ]},
                {"role": "user", "content": [{"type": "text", "text": "Say hello."}], "timestamp": 0},
            ]},
            "options": {"maxTokens": 500, "reasoning": "high", "sessionId": "session-1"},
        })
    );
}

async fn turn(name: &str) -> (AssistantMessage, Context) {
    let mut context = ask("What is 1 + 1?");
    let (events, _) = exchange(CLAUDE, stream(name), &context, &no_retries(), None).await;
    let message = final_message(&events).clone();
    context.messages.push(Message::Assistant(message.clone()));
    for call in message.tool_calls() {
        context
            .messages
            .push(Message::tool_result(call, "2", false));
    }
    (message, context)
}

async fn sent(id: &str, context: &Context) -> Value {
    let (_, request) = exchange(id, stream("text.sse"), context, &no_retries(), None).await;
    request.body["context"]["messages"].clone()
}

#[tokio::test]
async fn signatures_go_back_only_to_the_model_that_made_them() {
    let (message, context) = turn("thinking_tool.sse").await;
    assert_eq!(message.stop_reason, StopReason::ToolUse);
    assert_eq!(
        message.content,
        [
            AssistantContent::Thinking {
                text: "Let me think.".into(),
                opaque: Some(json!({"thinkingSignature": "c2lnbmVk"})),
            },
            AssistantContent::Thinking {
                text: String::new(),
                opaque: Some(json!({"thinkingSignature": "cmVkYWN0ZWQ=", "redacted": true})),
            },
            call(
                "call_1",
                "1 + 1",
                Some(json!({"thoughtSignature": "dGhvdWdodA=="}))
            ),
        ]
    );

    let same = sent(CLAUDE, &context).await;
    assert_eq!(
        same[2]["content"],
        json!([
            {"type": "thinking", "thinking": "Let me think.", "thinkingSignature": "c2lnbmVk"},
            {"type": "thinking", "thinking": "", "thinkingSignature": "cmVkYWN0ZWQ=", "redacted": true},
            {"type": "toolCall", "id": "call_1", "name": "run", "arguments": {"code": "1 + 1"}, "thoughtSignature": "dGhvdWdodA=="},
        ])
    );
    for (key, value) in [
        ("role", json!("assistant")),
        ("api", json!("pi-messages")),
        ("provider", json!("radius")),
        ("model", json!(CLAUDE)),
        ("stopReason", json!("toolUse")),
        ("responseId", json!("resp_1")),
    ] {
        assert_eq!(same[2][key], value, "{key}");
    }
    assert_eq!(same[2]["usage"]["totalTokens"], json!(19));
    assert_eq!(
        same[3],
        json!({
            "role": "toolResult", "toolCallId": "call_1", "toolName": "run",
            "content": [{"type": "text", "text": "2"}], "isError": false, "timestamp": 0,
        })
    );

    let other = sent(GPT, &context).await;
    assert_eq!(
        other[2]["content"],
        json!([
            {"type": "text", "text": "<thinking>\nLet me think.\n</thinking>"},
            {"type": "toolCall", "id": "call_1", "name": "run", "arguments": {"code": "1 + 1"}},
        ])
    );
}

#[tokio::test]
async fn parallel_tool_calls_with_and_without_deltas() {
    let (message, _) = turn("parallel_tool_calls.sse").await;
    assert_eq!(
        message.content,
        [call("call_a", "1", None), call("call_b", "2", None)]
    );
}

#[tokio::test]
async fn turns_that_fail_keep_what_arrived() {
    let provider = |message: &str| AiError::Provider {
        message: message.into(),
    };
    let protocol = |message: &str| AiError::Protocol {
        message: message.into(),
    };
    let start = "data: {\"type\":\"start\"}\n\n";
    let event = |event: Value| Reply::Stream(format!("{start}data: {event}\n\n"));
    let cases = [
        (
            stream("refusal.sse"),
            "I can't help with that.",
            AiError::Refusal,
        ),
        (
            stream("stream_error.sse"),
            "Partial",
            provider("Overloaded"),
        ),
        (
            stream("abort.sse"),
            "Hel",
            protocol("stream ended before done or error"),
        ),
        (
            event(json!({"type": "text_start", "contentIndex": 4_294_967_000_u64})),
            "",
            protocol("bad contentIndex 4294967000 in text_start"),
        ),
        (
            event(json!({"type": "text_delta", "contentIndex": 0, "delta": "x"})),
            "",
            protocol("bad contentIndex 0 in text_delta"),
        ),
        (
            event(json!({"type": "text_start"})),
            "",
            protocol("bad contentIndex null in text_start"),
        ),
    ];
    for (reply, partial, expected) in cases {
        let (events, _) = exchange(CLAUDE, reply, &ask("Go."), &no_retries(), None).await;
        let Some(StreamEvent::Error { error, partial: p }) = events.last() else {
            panic!("{expected:?}: {events:?}")
        };
        assert_eq!((error, p.text().as_str()), (&expected, partial));
    }
}

#[tokio::test]
async fn cancelling_keeps_the_partial_text() {
    let reply = Reply::Hang(fixture("pi_messages", "abort.sse"));
    let (events, _) = exchange(CLAUDE, reply, &ask("Go."), &no_retries(), Some(3)).await;
    let Some(StreamEvent::Error { error, partial }) = events.last() else {
        panic!("{events:?}")
    };
    assert_eq!((error, partial.text()), (&AiError::Aborted, "Hel".into()));
}
