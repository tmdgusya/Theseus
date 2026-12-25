//! The Responses API as its three servers speak it: OpenAI (and those that copy it), Azure and
//! the ChatGPT backend. The models are the bundled ones, pointed at a local server.

mod support;

use std::sync::Arc;

use serde_json::{Value, json};
use support::{
    Recorded, Reply, Server, ask, collect, final_message, fixture, no_retries, run_tool,
};
use theseus_ai::{
    AiError, AssistantContent, AssistantMessage, Catalog, Client, Context, Keyring, Message, Model,
    Options, StopReason, StreamEvent, ThinkingLevel, ToolCall, ToolCallId, UserContent,
};

const DIR: &str = "openai-responses";
const OPENAI: &str = "openai/gpt-6.1-sol";
const AZURE: &str = "azure/gpt-6.1-sol";
const CODEX: &str = "openai-codex/gpt-6.1-sol";

/// A bundled model whose provider's base URL is the local server.
fn model(server: &Server, name: &str) -> Model {
    let url = &server.base_url;
    let provider = name.split('/').next().unwrap();
    let user = match provider {
        // Keyed by signing in, which also names the account.
        "openai-codex" => format!(
            "base_url = \"{url}/backend-api\"\napi_key = \"test-key\"\nheaders = {{ chatgpt-account-id = \"acct-1\" }}"
        ),
        "azure" => format!("base_url_env = \"TEST_AZURE_URL\"\nbase_url = \"{url}/openai/v1\""),
        _ => format!("base_url = \"{url}/v1\"\napi_key = \"test-key\""),
    };
    let user = format!("[providers.{provider}]\n{user}");
    Catalog::load(&user).unwrap().resolve(name).unwrap().clone()
}

/// A client whose only settings are Azure's, with one deployment under a name of its own.
fn client() -> Client {
    Client::with_keyring(Arc::new(Keyring::with_env(|name| {
        let value = match name {
            "AZURE_OPENAI_API_KEY" => "test-key",
            "AZURE_OPENAI_API_VERSION" => "2026-01-01",
            "AZURE_OPENAI_DEPLOYMENT_NAME_MAP" => {
                "gpt-6.1-sol = my-sol, deepseek-v4-pro=my-deepseek"
            }
            _ => return None,
        };
        Some(value.to_owned())
    })))
}

async fn exchange(
    name: &str,
    reply: Reply,
    context: &Context,
    options: &Options,
    cancel_after: Option<usize>,
) -> (Vec<StreamEvent>, Recorded) {
    let server = Server::start(vec![reply]).await;
    let model = model(&server, name);
    let events = collect(&client(), &model, context, options, cancel_after).await;
    let mut requests = server.requests();
    assert_eq!(requests.len(), 1, "{events:?}");
    (events, requests.remove(0))
}

async fn stream(name: &str, file: &str, context: &Context) -> (Vec<StreamEvent>, Recorded) {
    let reply = Reply::Stream(fixture(DIR, file));
    exchange(name, reply, context, &no_retries(), None).await
}

/// The body sent for `options`, and the warnings about it.
async fn sent(name: &str, context: &Context, options: Options) -> (Recorded, Vec<String>) {
    let options = Options {
        max_retries: Some(0),
        ..options
    };
    let reply = Reply::Stream(fixture(DIR, "text.sse"));
    let (events, request) = exchange(name, reply, context, &options, None).await;
    let warnings = events.into_iter().filter_map(|event| match event {
        StreamEvent::Warning { message } => Some(message),
        _ => None,
    });
    (request, warnings.collect())
}

fn text(text: &str) -> AssistantContent {
    AssistantContent::Text {
        text: text.into(),
        opaque: None,
    }
}

/// Finished text, with what the API wants back beside it.
fn said(text: &str, opaque: Value) -> AssistantContent {
    AssistantContent::Text {
        text: text.into(),
        opaque: Some(opaque),
    }
}

fn call(id: &str, code: &str, item: &str) -> ToolCall {
    ToolCall {
        id: ToolCallId(id.into()),
        name: "run".into(),
        arguments: json!({"code": code}),
        opaque: Some(json!({"id": item})),
    }
}

fn reasoning(sealed: &str) -> Value {
    json!({
        "type": "reasoning",
        "id": "rs_1",
        "summary": [
            {"type": "summary_text", "text": "First."},
            {"type": "summary_text", "text": "Then."},
        ],
        "encrypted_content": sealed,
    })
}

fn failure(events: &[StreamEvent]) -> (&AiError, &AssistantMessage) {
    match events.last() {
        Some(StreamEvent::Error { error, partial }) => (error, partial),
        other => panic!("expected an error, got {other:?}"),
    }
}

#[tokio::test]
async fn text_streams_with_usage_and_cost() {
    let (events, _) = stream(OPENAI, "text.sse", &ask("Say hello.")).await;
    let message = final_message(&events).clone();
    assert_eq!(
        events,
        [
            StreamEvent::Start,
            StreamEvent::TextStart { index: 0 },
            StreamEvent::TextDelta {
                index: 0,
                delta: "Hello".into()
            },
            StreamEvent::TextDelta {
                index: 0,
                delta: ", world".into()
            },
            StreamEvent::TextEnd {
                index: 0,
                text: "Hello, world".into()
            },
            StreamEvent::Done {
                message: message.clone()
            },
        ]
    );
    assert_eq!(message.stop_reason, StopReason::Stop);
    assert_eq!(message.response_id.as_deref(), Some("resp_1"));
    let usage = &message.usage;
    // The 12 input tokens on the wire include the 4 cached ones.
    assert_eq!((usage.input, usage.cache_read, usage.output), (8, 4, 5));
    assert!(usage.cost.total > 0.0);
}

#[tokio::test]
async fn thinking_and_a_call_keep_what_the_model_needs_back() {
    for (name, file, sealed) in [
        (OPENAI, "thinking_tool_call.sse", "SEALED-REASONING"),
        (CODEX, "thinking_tool_call.sse", "SEALED-REASONING"),
        // Azure sent the encrypted content only with the finished response.
        (AZURE, "late_seal.sse", "LATE-SEAL"),
    ] {
        let (events, _) = stream(name, file, &ask("What is 1 + 1?")).await;
        let message = final_message(&events);
        assert_eq!(message.stop_reason, StopReason::ToolUse, "{name}");
        assert_eq!(
            message.content,
            [
                AssistantContent::Thinking {
                    text: "First.\n\nThen.".into(),
                    opaque: Some(reasoning(sealed)),
                },
                AssistantContent::ToolCall(call("call_run_1", "1 + 1", "fc_1")),
            ],
            "{name}"
        );
        let ends = events
            .iter()
            .filter(|event| matches!(event, StreamEvent::ThinkingEnd { .. }));
        assert_eq!(ends.count(), 1, "{name}");
    }
}

#[tokio::test]
async fn interleaved_calls_stay_apart() {
    let (events, _) = stream(OPENAI, "parallel_tool_calls.sse", &ask("Compute.")).await;
    let message = final_message(&events);
    assert_eq!(
        message.content,
        [
            AssistantContent::ToolCall(call("call_a", "1", "fc_a")),
            AssistantContent::ToolCall(call("call_b", "2", "fc_b")),
        ]
    );
    assert_eq!(message.stop_reason, StopReason::ToolUse);
}

#[tokio::test]
async fn items_that_only_arrive_whole_are_read() {
    let (events, _) = stream(CODEX, "terse.sse", &ask("Go.")).await;
    let message = final_message(&events);
    assert_eq!(
        message.content,
        [
            said("Calling.", json!({"id": "msg_1", "phase": "commentary"})),
            AssistantContent::ToolCall(call("call_run_1", "1 + 1", "fc_1")),
        ]
    );
    let usage = &message.usage;
    assert_eq!(
        (usage.input, usage.cache_read, usage.cache_write),
        (10, 4, 6)
    );
}

#[tokio::test]
async fn a_comment_on_the_way_goes_back_as_one_but_only_to_its_model() {
    let mut context = ask("Go.");
    let (events, _) = stream(OPENAI, "terse.sse", &context).await;
    let turn = final_message(&events).clone();
    let results: Vec<Message> = turn
        .tool_calls()
        .map(|call| Message::tool_result(call, "2", false))
        .collect();
    context.messages.push(Message::Assistant(turn));
    context.messages.extend(results);

    let (own, _) = sent(OPENAI, &context, Options::default()).await;
    let item = &own.body["input"][2];
    assert_eq!(
        (&item["id"], &item["phase"]),
        (&json!("msg_1"), &json!("commentary"))
    );

    let (other, _) = sent(AZURE, &context, Options::default()).await;
    let item = &other.body["input"][2];
    assert_eq!(
        (&item["id"], item.get("phase")),
        (&json!("msg_2"), None),
        "{item}"
    );
}

#[tokio::test]
async fn a_turn_that_did_not_finish_says_why() {
    let provider = |message: &str| AiError::Provider {
        message: message.into(),
    };
    for (file, error, content) in [
        (
            "refusal.sse",
            AiError::Refusal,
            vec![said("I can't help with that.", json!({"id": "msg_a0"}))],
        ),
        (
            "stream_error.sse",
            provider("server_error: Overloaded"),
            vec![text("Partial")],
        ),
        (
            "failed.sse",
            provider("rate_limit_exceeded: Slow down"),
            vec![],
        ),
        (
            "early_eof.sse",
            AiError::Protocol {
                message: "stream ended before response.completed".into(),
            },
            vec![text("Partial")],
        ),
    ] {
        for name in [OPENAI, AZURE, CODEX] {
            let (events, _) = stream(name, file, &ask("Go.")).await;
            let (got, partial) = failure(&events);
            assert_eq!((got, &partial.content), (&error, &content), "{name} {file}");
        }
    }

    let (events, _) = stream(OPENAI, "unfinished_call.sse", &ask("Go.")).await;
    assert!(matches!(failure(&events).0, AiError::Protocol { .. }));

    let (events, _) = stream(OPENAI, "incomplete.sse", &ask("Go.")).await;
    assert_eq!(final_message(&events).stop_reason, StopReason::Length);
}

#[tokio::test]
async fn cancelling_keeps_what_arrived() {
    let reply = Reply::Hang(fixture(DIR, "early_eof.sse"));
    let (events, _) = exchange(OPENAI, reply, &ask("Go."), &no_retries(), Some(3)).await;
    let (error, partial) = failure(&events);
    assert_eq!(error, &AiError::Aborted);
    assert_eq!(partial.content, [text("Partial")]);
}

#[tokio::test]
async fn each_server_gets_its_url_key_and_body() {
    let context = ask("Say hello.");
    let input = json!([
        {"role": "developer", "content": "You are terse."},
        {"role": "user", "content": [{"type": "input_text", "text": "Say hello."}]},
    ]);
    let tool = |strict: Value| {
        json!([{
            "type": "function",
            "name": "run",
            "description": "Run a script and return its result.",
            "parameters": run_tool().parameters,
            "strict": strict,
        }])
    };
    let options = || Options {
        thinking: Some(ThinkingLevel::High),
        session: Some("s".repeat(70)),
        max_output: Some(1000),
        ..Options::default()
    };
    let body = |model: &str, strict: Value| {
        json!({
            "model": model,
            "input": input,
            "tools": tool(strict),
            "stream": true,
            "store": false,
            "include": ["reasoning.encrypted_content"],
            "reasoning": {"effort": "high", "summary": "auto"},
            "max_output_tokens": 1000,
            "prompt_cache_key": "s".repeat(64),
        })
    };

    let (request, warnings) = sent(OPENAI, &context, options()).await;
    assert_eq!(warnings, [""; 0]);
    assert_eq!(request.path, "/v1/responses");
    assert_eq!(request.header("authorization"), Some("Bearer test-key"));
    assert_eq!(request.header("session-id"), Some(&*"s".repeat(70)));
    assert_eq!(request.body, body("gpt-6.1-sol", json!(false)));

    let (request, warnings) = sent(AZURE, &context, options()).await;
    assert_eq!(warnings, [""; 0]);
    assert_eq!(request.path, "/openai/v1/responses?api-version=2026-01-01");
    assert_eq!(request.header("api-key"), Some("test-key"));
    assert_eq!(request.header("authorization"), None);
    assert_eq!(request.body, body("my-sol", json!(false)));

    let (request, warnings) = sent(CODEX, &context, options()).await;
    assert_eq!(warnings, [""; 0]);
    assert_eq!(request.path, "/backend-api/codex/responses");
    for (name, value) in [
        ("authorization", "Bearer test-key"),
        ("chatgpt-account-id", "acct-1"),
        ("originator", "theseus"),
        ("openai-beta", "responses=experimental"),
        ("session-id", &"s".repeat(64)),
        ("x-client-request-id", &"s".repeat(64)),
    ] {
        assert_eq!(request.header(name), Some(value), "{name}");
    }
    let mut expected = body("gpt-6.1-sol", Value::Null);
    expected["text"] = json!({"verbosity": "low"});
    expected["tool_choice"] = json!("auto");
    expected["parallel_tool_calls"] = json!(true);
    assert_eq!(request.body, expected);
}

#[tokio::test]
async fn azure_chat_completions_share_the_endpoint_and_deployments() {
    let done = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let reply = Reply::Stream(done.into());
    let name = "azure/deepseek-v4-pro";
    let (_, request) = exchange(name, reply, &ask("Go."), &no_retries(), None).await;
    assert_eq!(request.path, "/openai/v1/chat/completions");
    assert_eq!(request.header("authorization"), Some("Bearer test-key"));
    assert_eq!(request.body["model"], json!("my-deepseek"));
}

#[tokio::test]
async fn providers_that_differ_get_their_own_headers() {
    let session = || Options {
        session: Some("s-1".into()),
        ..Options::default()
    };
    let names = ["session-id", "x-client-request-id", "x-opencode-session"];
    let first = |provider: &str| {
        let catalog = Catalog::load("").unwrap();
        let mut models = catalog.models();
        let found = models.find(|m| m.provider.0 == provider && m.api.as_str() == DIR);
        format!("{provider}/{}", found.unwrap().id)
    };

    let (request, _) = sent(&first("opencode"), &ask("Go."), session()).await;
    assert_eq!(
        names.map(|name| request.header(name)),
        [None, Some("s-1"), Some("s-1")]
    );
    assert_eq!(request.body["tools"][0].get("strict"), None);

    let (request, _) = sent(&first("cloudflare-ai-gateway"), &ask("Go."), session()).await;
    let key = request.header("cf-aig-authorization");
    assert_eq!(key, Some("Bearer test-key"));
    assert_eq!(request.header("authorization"), None);

    let copilot = first("github-copilot");
    let headers = ["x-initiator", "openai-intent", "copilot-vision-request"];
    let (request, _) = sent(&copilot, &ask("Go."), session()).await;
    assert_eq!(
        headers.map(|name| request.header(name)),
        [Some("user"), Some("conversation-edits"), None]
    );
    let mut context = ask("Look.");
    context.messages.push(Message::ToolResult {
        call_id: ToolCallId("call_1".into()),
        tool: "run".into(),
        content: vec![UserContent::Image {
            mime_type: "image/png".into(),
            data: "AAAA".into(),
        }],
        is_error: false,
    });
    let (request, _) = sent(&copilot, &context, session()).await;
    assert_eq!(
        headers.map(|name| request.header(name)),
        [Some("agent"), Some("conversation-edits"), Some("true")]
    );
    assert_eq!(
        request.body["input"][2]["output"],
        json!([{"type": "input_image", "detail": "auto", "image_url": "data:image/png;base64,AAAA"}])
    );
}

#[tokio::test]
async fn what_the_api_cannot_honor_is_said() {
    let options = Options {
        stop: vec!["END".into()],
        max_output: Some(1),
        ..Options::default()
    };
    let (request, warnings) = sent(OPENAI, &ask("Go."), options).await;
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert_eq!(request.body["max_output_tokens"], json!(16));
    assert_eq!(request.body.get("stop"), None);
    assert_eq!(
        request.body.get("reasoning"),
        None,
        "no level was asked for"
    );

    let off = || Options {
        thinking: Some(ThinkingLevel::Off),
        ..Options::default()
    };
    let catalog = Catalog::load("").unwrap();
    let can_stop = |provider: &str| {
        let mut models = catalog.models();
        let found = models.find(|m| {
            m.provider.0 == provider
                && m.api.as_str() == DIR
                && m.thinking.contains(&ThinkingLevel::Off)
        });
        format!("{provider}/{}", found.unwrap().id)
    };
    let (request, warnings) = sent(&can_stop("openai"), &ask("Go."), off()).await;
    assert_eq!(warnings, [""; 0]);
    assert_eq!(request.body["reasoning"], json!({"effort": "none"}));
    let (request, warnings) = sent(&can_stop("github-copilot"), &ask("Go."), off()).await;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(request.body.get("reasoning"), None);
}

#[tokio::test]
async fn a_sign_in_without_an_account_fails_before_any_request() {
    let server = Server::start(Vec::new()).await;
    let mut model = model(&server, CODEX);
    model.endpoint.headers.clear();
    let events = collect(&client(), &model, &ask("Go."), &no_retries(), None).await;
    assert!(matches!(
        events.as_slice(),
        [StreamEvent::Error {
            error: AiError::Auth { .. },
            ..
        }]
    ));
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn reasoning_goes_back_to_its_own_model_only() {
    let (events, _) = stream(OPENAI, "thinking_tool_call.sse", &ask("What is 1 + 1?")).await;
    let turn = final_message(&events).clone();
    let call = turn.tool_calls().next().unwrap().clone();
    let mut cut = turn.clone();
    cut.content.truncate(1);
    cut.stop_reason = StopReason::Length;
    let mut context = ask("What is 1 + 1?");
    context.messages.extend([
        Message::Assistant(turn),
        Message::tool_result(&call, "2", false),
        Message::tool_result(&call, "", false),
        Message::Assistant(cut),
    ]);
    // The transcript is stored between turns; replay must work from the stored form.
    let stored = serde_json::to_string(&context).unwrap();
    let context: Context = serde_json::from_str(&stored).unwrap();

    let arguments = "{\"code\":\"1 + 1\"}";
    let results = [
        json!({"type": "function_call_output", "call_id": "call_run_1", "output": "2"}),
        json!({"type": "function_call_output", "call_id": "call_run_1", "output": "(no tool output)"}),
    ];
    let (request, _) = sent(OPENAI, &context, Options::default()).await;
    let input = request.body["input"].as_array().unwrap();
    assert_eq!(
        input[2..],
        [
            reasoning("SEALED-REASONING"),
            json!({
                "type": "function_call", "id": "fc_1", "call_id": "call_run_1", "name": "run",
                "arguments": arguments, "status": "completed",
            }),
            results[0].clone(),
            results[1].clone(),
        ],
        "a turn cut off while thinking leaves nothing the API would take back"
    );

    for name in [CODEX, AZURE] {
        let (request, _) = sent(name, &context, Options::default()).await;
        let input = request.body["input"].as_array().unwrap();
        assert_eq!(
            input[2],
            json!({
                "type": "message", "role": "assistant", "id": "msg_2", "status": "completed",
                "content": [{
                    "type": "output_text",
                    "text": "<thinking>\nFirst.\n\nThen.\n</thinking>",
                    "annotations": [],
                }],
            }),
            "{name}"
        );
        assert_eq!(
            input[3],
            json!({
                "type": "function_call", "call_id": "call_run_1", "name": "run",
                "arguments": arguments, "status": "completed",
            }),
            "{name}"
        );
        let body = request.body.to_string();
        for leaked in ["SEALED-REASONING", "rs_1", "fc_1"] {
            assert!(!body.contains(leaked), "{leaked} reached {name}");
        }
    }
}
