//! Api contract: one scenario table, run against `anthropic-messages` and
//! `openai-completions` (each through a local server replaying hand-written SSE fixtures)
//! and against the mock. All three must produce the same unified event sequence.

mod support;

use serde_json::json;
use support::{
    Recorded, Reply, Server, any_model, ask, collect, fixture, model, no_retries, normalize,
    run_tool,
};
use theseus_ai::{
    AiError, ApiId, AssistantContent, AssistantMessage, Context, Message, MockApi, MockEnd,
    MockTurn, ModelRef, Options, ProviderId, StopReason, StreamEvent, ToolCall, ToolCallId, Usage,
};

enum Wire {
    Stream,
    /// The server stops mid-stream and waits; the test cancels.
    Hang,
    Status(u16),
}

struct Scenario {
    name: &'static str,
    wire: Wire,
    context: Context,
    mock: MockTurn,
    cancel_after: Option<usize>,
    expected: Vec<StreamEvent>,
}

/// What every fixture reports: 12 prompt tokens of which 4 were cached, 5 output tokens.
fn usage() -> Usage {
    Usage {
        input: 8,
        output: 5,
        cache_read: 4,
        cache_write: 0,
        ..Usage::default()
    }
}

fn text(text: &str) -> AssistantContent {
    AssistantContent::Text {
        text: text.into(),
        opaque: None,
    }
}

fn run_call() -> ToolCall {
    ToolCall {
        id: ToolCallId("tc_run_1".into()),
        name: "run".into(),
        arguments: json!({"code": "1 + 1"}),
        opaque: None,
    }
}

fn done(content: Vec<AssistantContent>, stop_reason: StopReason) -> StreamEvent {
    StreamEvent::Done {
        message: AssistantMessage {
            content,
            stop_reason,
            usage: usage(),
            model: any_model(),
            response_id: None,
        },
    }
}

fn failed(content: Vec<AssistantContent>, error: AiError) -> StreamEvent {
    StreamEvent::Error {
        partial: AssistantMessage {
            content,
            stop_reason: StopReason::Failed(error.clone()),
            usage: Usage::default(),
            model: any_model(),
            response_id: None,
        },
        error,
    }
}

fn round_trip_context() -> Context {
    let call = run_call();
    let earlier = AssistantMessage {
        content: vec![AssistantContent::ToolCall(call.clone())],
        stop_reason: StopReason::ToolUse,
        usage: Usage::default(),
        model: ModelRef {
            provider: ProviderId("earlier".into()),
            api: ApiId::new("earlier"),
            id: "earlier".into(),
        },
        response_id: None,
    };
    Context {
        system: "You are terse.".into(),
        messages: vec![
            Message::user("What is 1 + 1?"),
            Message::Assistant(earlier),
            Message::tool_result(&call, "2", false),
        ],
        tools: vec![run_tool()],
    }
}

fn scenarios() -> Vec<Scenario> {
    use StreamEvent::*;
    let overloaded = AiError::Provider {
        message: "Overloaded".into(),
    };
    let bad_request = AiError::Http {
        status: 400,
        message: "max_tokens: too large".into(),
    };
    vec![
        Scenario {
            name: "text",
            wire: Wire::Stream,
            context: ask("Say hello."),
            mock: MockTurn::new()
                .text_chunks(["Hello", ", world"])
                .usage(usage()),
            cancel_after: None,
            expected: vec![
                Start,
                TextStart { index: 0 },
                TextDelta {
                    index: 0,
                    delta: "Hello".into(),
                },
                TextDelta {
                    index: 0,
                    delta: ", world".into(),
                },
                TextEnd {
                    index: 0,
                    text: "Hello, world".into(),
                },
                done(vec![text("Hello, world")], StopReason::Stop),
            ],
        },
        Scenario {
            name: "thinking",
            wire: Wire::Stream,
            context: ask("What is 2 + 2?"),
            mock: MockTurn::new()
                .thinking_chunks(["Let me ", "think."])
                .text("Answer: 4")
                .usage(usage()),
            cancel_after: None,
            expected: vec![
                Start,
                ThinkingStart { index: 0 },
                ThinkingDelta {
                    index: 0,
                    delta: "Let me ".into(),
                },
                ThinkingDelta {
                    index: 0,
                    delta: "think.".into(),
                },
                ThinkingEnd {
                    index: 0,
                    text: "Let me think.".into(),
                },
                TextStart { index: 1 },
                TextDelta {
                    index: 1,
                    delta: "Answer: 4".into(),
                },
                TextEnd {
                    index: 1,
                    text: "Answer: 4".into(),
                },
                done(
                    vec![
                        AssistantContent::Thinking {
                            text: "Let me think.".into(),
                            opaque: None,
                        },
                        text("Answer: 4"),
                    ],
                    StopReason::Stop,
                ),
            ],
        },
        Scenario {
            name: "tool_call",
            wire: Wire::Stream,
            context: ask("What is 1 + 1?"),
            mock: MockTurn::new()
                .text("I'll compute it.")
                .tool_call_chunks("tc_run_1", "run", ["{\"code\":", " \"1 + 1\"}"])
                .usage(usage()),
            cancel_after: None,
            expected: vec![
                Start,
                TextStart { index: 0 },
                TextDelta {
                    index: 0,
                    delta: "I'll compute it.".into(),
                },
                TextEnd {
                    index: 0,
                    text: "I'll compute it.".into(),
                },
                ToolCallStart {
                    index: 1,
                    id: ToolCallId("tc_run_1".into()),
                    name: "run".into(),
                },
                ToolCallDelta {
                    index: 1,
                    delta: "{\"code\":".into(),
                    partial_args: json!({}),
                },
                ToolCallDelta {
                    index: 1,
                    delta: " \"1 + 1\"}".into(),
                    partial_args: json!({"code": "1 + 1"}),
                },
                ToolCallEnd {
                    index: 1,
                    call: run_call(),
                },
                done(
                    vec![
                        text("I'll compute it."),
                        AssistantContent::ToolCall(run_call()),
                    ],
                    StopReason::ToolUse,
                ),
            ],
        },
        Scenario {
            name: "parallel_tool_calls",
            wire: Wire::Stream,
            context: ask("Compute 1 and 2."),
            mock: MockTurn::new()
                .tool_call_chunks("tc_a", "run", ["{\"code\": \"1\"}"])
                .tool_call_chunks("tc_b", "run", ["{\"code\": \"2\"}"])
                .usage(usage()),
            cancel_after: None,
            expected: {
                let call = |id: &str, code: &str| ToolCall {
                    id: ToolCallId(id.into()),
                    name: "run".into(),
                    arguments: json!({"code": code}),
                    opaque: None,
                };
                vec![
                    Start,
                    ToolCallStart {
                        index: 0,
                        id: ToolCallId("tc_a".into()),
                        name: "run".into(),
                    },
                    ToolCallDelta {
                        index: 0,
                        delta: "{\"code\": \"1\"}".into(),
                        partial_args: json!({"code": "1"}),
                    },
                    ToolCallEnd {
                        index: 0,
                        call: call("tc_a", "1"),
                    },
                    ToolCallStart {
                        index: 1,
                        id: ToolCallId("tc_b".into()),
                        name: "run".into(),
                    },
                    ToolCallDelta {
                        index: 1,
                        delta: "{\"code\": \"2\"}".into(),
                        partial_args: json!({"code": "2"}),
                    },
                    ToolCallEnd {
                        index: 1,
                        call: call("tc_b", "2"),
                    },
                    done(
                        vec![
                            AssistantContent::ToolCall(call("tc_a", "1")),
                            AssistantContent::ToolCall(call("tc_b", "2")),
                        ],
                        StopReason::ToolUse,
                    ),
                ]
            },
        },
        Scenario {
            name: "round_trip",
            wire: Wire::Stream,
            context: round_trip_context(),
            mock: MockTurn::new().text("The answer is 2.").usage(usage()),
            cancel_after: None,
            expected: vec![
                Start,
                TextStart { index: 0 },
                TextDelta {
                    index: 0,
                    delta: "The answer is 2.".into(),
                },
                TextEnd {
                    index: 0,
                    text: "The answer is 2.".into(),
                },
                done(vec![text("The answer is 2.")], StopReason::Stop),
            ],
        },
        Scenario {
            name: "refusal",
            wire: Wire::Stream,
            context: ask("Help me with something disallowed."),
            mock: MockTurn::new()
                .text("I can't help with that.")
                .end(MockEnd::Refusal),
            cancel_after: None,
            expected: vec![
                Start,
                TextStart { index: 0 },
                TextDelta {
                    index: 0,
                    delta: "I can't help with that.".into(),
                },
                TextEnd {
                    index: 0,
                    text: "I can't help with that.".into(),
                },
                failed(vec![text("I can't help with that.")], AiError::Refusal),
            ],
        },
        Scenario {
            name: "stream_error",
            wire: Wire::Stream,
            context: ask("Say something long."),
            mock: MockTurn::new()
                .text("Partial")
                .end(MockEnd::Fail(overloaded.clone())),
            cancel_after: None,
            expected: vec![
                Start,
                TextStart { index: 0 },
                TextDelta {
                    index: 0,
                    delta: "Partial".into(),
                },
                failed(vec![text("Partial")], overloaded),
            ],
        },
        Scenario {
            name: "http_error",
            wire: Wire::Status(400),
            context: ask("Say hello."),
            mock: MockTurn::new().end(MockEnd::Reject(bad_request.clone())),
            cancel_after: None,
            expected: vec![failed(Vec::new(), bad_request)],
        },
        Scenario {
            name: "abort",
            wire: Wire::Hang,
            context: ask("Say something long."),
            mock: MockTurn::new().text("Hel").end(MockEnd::Hang),
            cancel_after: Some(3),
            expected: vec![
                Start,
                TextStart { index: 0 },
                TextDelta {
                    index: 0,
                    delta: "Hel".into(),
                },
                failed(vec![text("Hel")], AiError::Aborted),
            ],
        },
    ]
}

/// Runs a scenario against an HTTP api: `alias` picks the model, `dir` the fixtures.
async fn run_http(
    scenario: &Scenario,
    alias: &str,
    dir: &str,
) -> (Vec<StreamEvent>, Vec<Recorded>) {
    let reply = match scenario.wire {
        Wire::Stream => Reply::Stream(fixture(dir, &format!("{}.sse", scenario.name))),
        Wire::Hang => Reply::Hang(fixture(dir, &format!("{}.sse", scenario.name))),
        Wire::Status(code) => Reply::Status {
            code,
            headers: Vec::new(),
            body: fixture(dir, &format!("{}.json", scenario.name)),
        },
    };
    let server = Server::start(vec![reply]).await;
    let model = model(&server.base_url, alias);
    let events = collect(
        &support::client(),
        &model,
        &scenario.context,
        &no_retries(),
        scenario.cancel_after,
    )
    .await;
    (events, server.requests())
}

async fn run_mock(scenario: &Scenario) -> (Vec<StreamEvent>, Vec<Context>) {
    let mock = MockApi::new([scenario.mock.clone()]);
    let client = support::client().with(mock.clone());
    let model = model("http://unused", "mock");
    let events = collect(
        &client,
        &model,
        &scenario.context,
        &no_retries(),
        scenario.cancel_after,
    )
    .await;
    (events, mock.requests())
}

#[tokio::test]
async fn every_api_streams_each_scenario_identically() {
    for scenario in scenarios() {
        let (anthropic, _) = run_http(&scenario, "anthropic", "anthropic").await;
        let (openai, _) = run_http(&scenario, "openai", "openai").await;
        let (mock, _) = run_mock(&scenario).await;
        for (api, events) in [
            ("anthropic-messages", anthropic),
            ("openai-completions", openai),
            ("mock", mock),
        ] {
            let events: Vec<StreamEvent> = events.into_iter().map(normalize).collect();
            assert_eq!(
                events, scenario.expected,
                "api {api}, scenario {}",
                scenario.name
            );
        }
    }
}

#[tokio::test]
async fn round_trip_sends_the_tool_result_in_each_wire_format() {
    let scenario = scenarios()
        .into_iter()
        .find(|scenario| scenario.name == "round_trip")
        .unwrap();
    let parameters = run_tool().parameters;

    let (_, requests) = run_http(&scenario, "anthropic", "anthropic").await;
    let [request] = requests.as_slice() else {
        panic!("expected one request, got {requests:?}")
    };
    assert_eq!(request.path, "/v1/messages");
    assert_eq!(request.header("x-api-key"), Some("test-anthropic-key"));
    assert_eq!(request.header("anthropic-version"), Some("2023-06-01"));
    assert_eq!(
        (
            &request.body["model"],
            &request.body["max_tokens"],
            &request.body["stream"],
            &request.body["system"]
        ),
        (
            &json!("claude-test"),
            &json!(8192),
            &json!(true),
            &json!("You are terse.")
        )
    );
    assert_eq!(
        request.body["messages"],
        json!([
            {"role": "user", "content": [{"type": "text", "text": "What is 1 + 1?"}]},
            {"role": "assistant", "content": [
                {"type": "tool_use", "id": "tc_run_1", "name": "run", "input": {"code": "1 + 1"}},
            ]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "tc_run_1", "content": [{"type": "text", "text": "2"}]},
            ]},
        ])
    );
    assert_eq!(
        request.body["tools"],
        json!([{"name": "run", "description": "Run a script and return its result.", "input_schema": parameters}])
    );

    let (_, requests) = run_http(&scenario, "openai", "openai").await;
    let [request] = requests.as_slice() else {
        panic!("expected one request, got {requests:?}")
    };
    assert_eq!(request.path, "/v1/chat/completions");
    assert_eq!(
        request.header("authorization"),
        Some("Bearer test-openai-key")
    );
    assert_eq!(
        request.body["stream_options"],
        json!({"include_usage": true})
    );
    assert_eq!(
        request.body["messages"],
        json!([
            {"role": "system", "content": "You are terse."},
            {"role": "user", "content": "What is 1 + 1?"},
            {"role": "assistant", "content": null, "tool_calls": [
                {"id": "tc_run_1", "type": "function", "function": {"name": "run", "arguments": "{\"code\":\"1 + 1\"}"}},
            ]},
            {"role": "tool", "tool_call_id": "tc_run_1", "content": "2"},
        ])
    );
    assert_eq!(
        request.body["tools"],
        json!([{"type": "function", "function": {
            "name": "run", "description": "Run a script and return its result.", "parameters": parameters,
        }}])
    );

    let (_, requests) = run_mock(&scenario).await;
    assert_eq!(requests, vec![scenario.context]);
}

#[tokio::test]
async fn cost_comes_from_catalog_prices() {
    let scenario = scenarios().into_iter().next().unwrap();
    for (alias, dir) in [("anthropic", "anthropic"), ("openai", "openai")] {
        let (events, _) = run_http(&scenario, alias, dir).await;
        let message = support::final_message(&events);
        // 8 input at $3, 5 output at $15, 4 cache reads at $0.30, per million tokens.
        let expected = (8.0 * 3.0 + 5.0 * 15.0 + 4.0 * 0.3) / 1_000_000.0;
        assert!(
            (message.usage.cost.total - expected).abs() < 1e-12,
            "{alias}: {:?}",
            message.usage.cost
        );
    }
}

#[tokio::test]
async fn rate_limits_are_retried_before_streaming() {
    let text = scenarios().into_iter().next().unwrap();
    for (alias, dir) in [("anthropic", "anthropic"), ("openai", "openai")] {
        let server = Server::start(vec![
            Reply::Status {
                code: 429,
                headers: vec![("retry-after", "0")],
                body: fixture(dir, "http_error.json"),
            },
            Reply::Stream(fixture(dir, "text.sse")),
        ])
        .await;
        let model = model(&server.base_url, alias);
        let options = Options {
            max_retries: Some(1),
            ..Options::default()
        };
        let events = collect(&support::client(), &model, &text.context, &options, None).await;
        let events: Vec<StreamEvent> = events.into_iter().map(normalize).collect();
        assert_eq!(events, text.expected, "{alias}");
        assert_eq!(server.requests().len(), 2, "{alias}");
    }
}

#[tokio::test]
async fn a_missing_key_fails_before_any_request() {
    let server = Server::start(Vec::new()).await;
    for alias in ["anthropic", "openai"] {
        let mut model = model(&server.base_url, alias);
        model.endpoint.auth =
            theseus_ai::Auth::Env(vec!["THESEUS_AI_TEST_VARIABLE_THAT_IS_NEVER_SET".into()]);
        let events = collect(&support::client(), &model, &ask("hi"), &no_retries(), None).await;
        assert!(
            matches!(
                events.as_slice(),
                [StreamEvent::Error {
                    error: AiError::Auth { .. },
                    ..
                }]
            ),
            "{alias}: {events:?}"
        );
    }
    assert!(server.requests().is_empty());
}
