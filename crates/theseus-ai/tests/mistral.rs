//! `mistral-conversations` through a local server.

mod support;

use serde_json::{Value, json};
use support::{
    Recorded, Reply, Server, ask, collect, final_message, fixture, no_retries, run_tool,
};
use theseus_ai::{
    AiError, AssistantContent, AssistantMessage, Catalog, Client, Context, Message, Model, Options,
    StopReason, StreamEvent, ThinkingLevel, ToolCall, ToolCallId,
};

const MEDIUM: &str = "mistral-medium-latest";
const GLM: &str = "zai-glm-5-4";

fn model(base_url: &str, id: &str) -> Model {
    let user =
        format!("[providers.mistral]\nbase_url = \"{base_url}\"\napi_key = \"test-mistral-key\"");
    let catalog = Catalog::load(&user).unwrap();
    catalog.resolve(&format!("mistral/{id}")).unwrap().clone()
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
    Reply::Stream(fixture("mistral", name))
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
        max_output: Some(500),
        stop: vec!["END".into()],
        session: Some("session-1".into()),
        ..no_retries()
    };
    let (events, request) = exchange(
        MEDIUM,
        stream("text.sse"),
        &ask("Say hello."),
        &options,
        None,
    )
    .await;

    let message = final_message(&events);
    assert_eq!(message.content, [text("Hello, wörld")]);
    assert_eq!(message.stop_reason, StopReason::Stop);
    assert_eq!(message.response_id.as_deref(), Some("cmpl-1"));
    let usage = &message.usage;
    assert_eq!((usage.input, usage.cache_read, usage.output), (8, 4, 5));

    assert_eq!(request.path, "/v1/chat/completions");
    assert_eq!(
        request.header("authorization"),
        Some("Bearer test-mistral-key")
    );
    assert_eq!(request.header("x-affinity"), Some("session-1"));
    let tool = run_tool();
    assert_eq!(
        request.body,
        json!({
            "model": MEDIUM,
            "stream": true,
            "messages": [
                {"role": "system", "content": "You are terse."},
                {"role": "user", "content": [{"type": "text", "text": "Say hello."}]},
            ],
            "tools": [{"type": "function", "function": {
                "name": tool.name, "description": tool.description, "parameters": tool.parameters, "strict": false,
            }}],
            "max_tokens": 500,
            "stop": ["END"],
            "prompt_cache_key": "session-1",
            "reasoning_effort": "high",
        })
    );
}

async fn turn(name: &str) -> (AssistantMessage, Context) {
    let mut context = ask("What is 1 + 1?");
    let (events, _) = exchange(MEDIUM, stream(name), &context, &no_retries(), None).await;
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
    request.body["messages"].clone()
}

#[tokio::test]
async fn thinking_goes_back_as_thinking_only_to_its_own_model() {
    let (message, context) = turn("thinking_tool.sse").await;
    assert_eq!(message.stop_reason, StopReason::ToolUse);
    let thought =
        json!({"type": "thinking", "thinking": [{"type": "text", "text": "Let me think."}]});
    assert_eq!(
        message.content,
        [
            AssistantContent::Thinking {
                text: "Let me think.".into(),
                opaque: Some(thought.clone()),
            },
            text("Computing."),
            call("aB3dE6gH9", "1 + 1"),
        ]
    );

    let made = json!([{
        "id": "aB3dE6gH9", "type": "function", "index": 0,
        "function": {"name": "run", "arguments": "{\"code\":\"1 + 1\"}"},
    }]);
    let result = json!({
        "role": "tool", "tool_call_id": "aB3dE6gH9", "name": "run",
        "content": [{"type": "text", "text": "2"}],
    });
    let spoken = json!({"type": "text", "text": "Computing."});
    let as_text = json!({"type": "text", "text": "<thinking>\nLet me think.\n</thinking>"});
    for (id, first) in [(MEDIUM, thought), (GLM, as_text)] {
        let messages = sent(id, &context).await;
        assert_eq!(
            messages.as_array().unwrap()[2..],
            [
                json!({"role": "assistant", "prefix": false, "content": [first, spoken], "tool_calls": made}),
                result.clone(),
            ],
            "{id}"
        );
    }
}

#[tokio::test]
async fn interleaved_tool_calls_come_apart() {
    let (message, _) = turn("parallel_tool_calls.sse").await;
    assert_eq!(
        message.content,
        [call("aaaaaaaaa", "1"), call("bbbbbbbbb", "2")]
    );
}

#[tokio::test]
async fn a_foreign_call_id_is_shortened_the_same_way_in_its_result() {
    let (_, mut context) = turn("thinking_tool.sse").await;
    let long = ToolCallId("toolu_01Abc-from-elsewhere".into());
    for message in &mut context.messages {
        match message {
            Message::Assistant(assistant) => {
                for block in &mut assistant.content {
                    if let AssistantContent::ToolCall(call) = block {
                        call.id = long.clone();
                    }
                }
            }
            Message::ToolResult { call_id, .. } => *call_id = long.clone(),
            Message::User { .. } => {}
        }
    }
    let messages = sent(MEDIUM, &context).await;
    let id = messages[2]["tool_calls"][0]["id"].as_str().unwrap();
    assert_eq!(id.len(), 9);
    assert_eq!(messages[3]["tool_call_id"], id);
}

#[tokio::test]
async fn turns_that_fail_keep_what_arrived() {
    let cases = [
        ("refusal.sse", "I can't help with that.", AiError::Refusal),
        (
            "stream_error.sse",
            "Partial",
            AiError::Provider {
                message: "Overloaded".into(),
            },
        ),
        (
            "abort.sse",
            "Hel",
            AiError::Protocol {
                message: "stream ended without a finish_reason".into(),
            },
        ),
    ];
    for (name, partial, expected) in cases {
        let (events, _) = exchange(MEDIUM, stream(name), &ask("Go."), &no_retries(), None).await;
        let Some(StreamEvent::Error { error, partial: p }) = events.last() else {
            panic!("{name}: {events:?}")
        };
        assert_eq!((error, p.text().as_str()), (&expected, partial), "{name}");
    }
}

#[tokio::test]
async fn cancelling_keeps_the_partial_text() {
    let reply = Reply::Hang(fixture("mistral", "abort.sse"));
    let (events, _) = exchange(MEDIUM, reply, &ask("Go."), &no_retries(), Some(3)).await;
    let Some(StreamEvent::Error { error, partial }) = events.last() else {
        panic!("{events:?}")
    };
    assert_eq!((error, partial.text()), (&AiError::Aborted, "Hel".into()));
}
