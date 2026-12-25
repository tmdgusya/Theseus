//! Cross-provider handoff: a transcript produced by anthropic-messages, thinking included,
//! is sent on to openai-completions, and back to the same anthropic model.

mod support;

use serde_json::json;
use support::{Reply, Server, collect, final_message, fixture, model, no_retries, run_tool};
use theseus_ai::{
    AiError, AssistantContent, AssistantMessage, Context, Message, StopReason, StreamEvent,
};

const SIGNATURE: &str = "EpwBCkYIBxgCKkDfixtureSignature0123456789abcdef==";
const REDACTED: &str = "EmwKAhgBEgy3va3pzix/LafPsn4aDFIT2Xlxh0L5L8rLVyIwxtE3rAFBa8cr3qpPkNRj2YfWXGmKDxH4mPnZ5sQ7vB5URj";
const LONG_ID: &str = "toolu_01HandoffIdThatIsLongerThanFortyCharacters";

/// Streams the anthropic fixture: signed thinking, redacted thinking, text, a `run` call.
async fn anthropic_turn() -> AssistantMessage {
    let server = Server::start(vec![Reply::Stream(fixture(
        "anthropic",
        "handoff_source.sse",
    ))])
    .await;
    let model = model(&server.base_url, "anthropic");
    let events = collect(
        &support::client(),
        &model,
        &support::ask("What is 1 + 1?"),
        &no_retries(),
        None,
    )
    .await;
    let message = final_message(&events).clone();
    assert_eq!(message.stop_reason, StopReason::ToolUse);
    message
}

fn transcript(turn: &AssistantMessage) -> Context {
    let call = turn.tool_calls().next().unwrap().clone();
    Context {
        system: String::new(),
        messages: vec![
            Message::user("What is 1 + 1?"),
            Message::Assistant(turn.clone()),
            Message::tool_result(&call, "2", false),
        ],
        tools: vec![run_tool()],
    }
}

async fn send(alias: &str, dir: &str, context: &Context) -> serde_json::Value {
    let server = Server::start(vec![Reply::Stream(fixture(dir, "round_trip.sse"))]).await;
    let model = model(&server.base_url, alias);
    let events = collect(&support::client(), &model, context, &no_retries(), None).await;
    assert!(
        matches!(events.last(), Some(StreamEvent::Done { .. })),
        "{events:?}"
    );
    server.requests().remove(0).body
}

#[tokio::test]
async fn anthropic_thinking_is_kept_whole_for_its_own_model() {
    let turn = anthropic_turn().await;
    assert_eq!(
        turn.content[0],
        AssistantContent::Thinking {
            text: "Let me think.".into(),
            opaque: Some(
                json!({"type": "thinking", "thinking": "Let me think.", "signature": SIGNATURE})
            ),
        }
    );

    let mut context = transcript(&turn);
    // A failed turn stays in the transcript but is not replayed.
    let mut aborted = turn.clone();
    aborted.stop_reason = StopReason::Failed(AiError::Aborted);
    context.messages.insert(1, Message::Assistant(aborted));

    // The transcript is stored between turns; replay must work from the stored form.
    let stored = serde_json::to_string(&context).unwrap();
    let context: Context = serde_json::from_str(&stored).unwrap();

    let body = send("anthropic", "anthropic", &context).await;
    assert_eq!(
        body["messages"],
        json!([
            {"role": "user", "content": [{"type": "text", "text": "What is 1 + 1?"}]},
            {"role": "assistant", "content": [
                {"type": "thinking", "thinking": "Let me think.", "signature": SIGNATURE},
                {"type": "redacted_thinking", "data": REDACTED},
                {"type": "text", "text": "I'll compute it."},
                {"type": "tool_use", "id": LONG_ID, "name": "run", "input": {"code": "1 + 1"}},
            ]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": LONG_ID, "content": [{"type": "text", "text": "2"}]},
            ]},
        ])
    );
}

#[tokio::test]
async fn anthropic_transcript_serializes_for_openai_completions() {
    let turn = anthropic_turn().await;
    let body = send("openai", "openai", &transcript(&turn)).await;

    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3, "{messages:#?}");
    assert_eq!(
        messages[0],
        json!({"role": "user", "content": "What is 1 + 1?"})
    );

    let call_id = messages[1]["tool_calls"][0]["id"].as_str().unwrap();
    assert!(
        call_id.len() <= 40 && call_id != LONG_ID,
        "id remapped to the 40-char limit: {call_id}"
    );
    assert_eq!(
        messages[1],
        json!({
            "role": "assistant",
            "content": "<thinking>\nLet me think.\n</thinking>\n\nI'll compute it.",
            "tool_calls": [
                {"id": call_id, "type": "function", "function": {"name": "run", "arguments": "{\"code\":\"1 + 1\"}"}},
            ],
        })
    );
    assert_eq!(
        messages[2],
        json!({"role": "tool", "tool_call_id": call_id, "content": "2"})
    );

    let sent = body.to_string();
    for leaked in [
        SIGNATURE,
        REDACTED,
        "signature",
        "redacted_thinking",
        "reasoning_content",
    ] {
        assert!(
            !sent.contains(leaked),
            "{leaked} must not reach another provider"
        );
    }
}
