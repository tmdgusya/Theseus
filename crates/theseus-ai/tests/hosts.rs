//! What the hosts behind openai-completions and anthropic-messages want that the protocols' owners
//! do not: reasoning data sent back in their own form, routing headers, their own usage fields.

mod support;

use serde_json::{Value, json};
use support::{Recorded, Reply, Server, ask, collect, final_message, no_retries};
use theseus_ai::{AiError, Auth, Catalog, Message, Model, Options, Secret, StopReason};

/// A bundled model, moved to the local server with a made-up key.
fn bundled(name: &str, base_url: &str) -> Model {
    at(Catalog::load("").unwrap().resolve(name).unwrap(), base_url)
}

fn at(model: &Model, base_url: &str) -> Model {
    let mut model = model.clone();
    model.endpoint.base_url = base_url.into();
    model.endpoint.base_url_env = None;
    model.endpoint.auth = Auth::Key(Secret::new("test-key"));
    model
}

/// The first bundled model of this provider and api.
fn any_of(provider: &str, api: &str) -> String {
    let catalog = Catalog::load("").unwrap();
    let model = catalog
        .models()
        .find(|m| m.provider.0 == provider && m.api.as_str() == api)
        .unwrap();
    format!("{provider}/{}", model.id)
}

fn sse(chunks: &[Value]) -> Reply {
    let mut body: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    body.push_str("data: [DONE]\n\n");
    Reply::Stream(body)
}

fn delta(delta: Value) -> Value {
    json!({"id": "r1", "choices": [{"index": 0, "delta": delta}]})
}

fn finish(reason: &str) -> Value {
    json!({"id": "r1", "choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
}

fn text_reply() -> Reply {
    sse(&[delta(json!({"content": "ok"})), finish("stop")])
}

/// Plays `first`, then sends its transcript back to `models` in turn; the requests that arrived.
async fn round_trip(first: Reply, name: &str, others: &[&str]) -> Vec<Recorded> {
    let replies = std::iter::once(first)
        .chain((0..=others.len()).map(|_| text_reply()))
        .collect();
    let server = Server::start(replies).await;
    let client = support::client();
    let model = bundled(name, &server.base_url);
    let mut context = ask("add");
    let events = collect(&client, &model, &context, &no_retries(), None).await;
    let message = final_message(&events).clone();
    assert!(
        !matches!(message.stop_reason, StopReason::Failed(_)),
        "{message:?}"
    );
    let calls: Vec<_> = message.tool_calls().cloned().collect();
    context.messages.push(Message::Assistant(message));
    for call in &calls {
        context
            .messages
            .push(Message::tool_result(call, "2", false));
    }
    for name in std::iter::once(&name).chain(others) {
        collect(
            &client,
            &bundled(name, &server.base_url),
            &context,
            &no_retries(),
            None,
        )
        .await;
    }
    server.requests()
}

fn tool_call() -> Value {
    json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function",
        "function": {"name": "run", "arguments": "{\"code\":\"1+1\"}"}}]})
}

#[tokio::test]
async fn openrouter_gets_its_reasoning_details_back_whole() {
    let piece =
        |text: &str| json!({"type": "reasoning.text", "index": 0, "format": "f", "text": text});
    let sealed = json!({"type": "reasoning.encrypted", "index": 1, "data": "xyz"});
    let first = sse(&[
        delta(json!({"reasoning": "one ", "reasoning_details": [piece("one ")]})),
        delta(json!({"reasoning": "two", "reasoning_details": [piece("two")]})),
        delta(json!({"reasoning_details": [
            {"type": "reasoning.text", "index": 0, "signature": "sig"}, sealed]})),
        delta(tool_call()),
        finish("tool_calls"),
    ]);
    let name = any_of("openrouter", "openai-completions");
    let other = any_of("groq", "openai-completions");
    let sent = round_trip(first, &name, &[&other]).await;

    let back = &sent[1].body["messages"][2];
    assert_eq!(
        back["reasoning_details"],
        json!([{"type": "reasoning.text", "index": 0, "format": "f", "text": "one two", "signature": "sig"}, sealed])
    );
    assert_eq!(
        back.get("reasoning"),
        None,
        "the details carry the text already"
    );
    assert_eq!(back["tool_calls"][0]["id"], "c1");

    let elsewhere = &sent[2].body["messages"][2];
    assert_eq!(elsewhere.get("reasoning_details"), None);
    assert!(!elsewhere.to_string().contains("xyz"), "{elsewhere}");
}

#[tokio::test]
async fn copilot_gets_its_sealed_reasoning_back_and_its_headers() {
    let first = sse(&[
        delta(json!({"reasoning_opaque": "sealed"})),
        delta(tool_call()),
        finish("tool_calls"),
    ]);
    let sent = round_trip(first, &any_of("github-copilot", "openai-completions"), &[]).await;
    assert_eq!(sent[0].header("x-initiator"), Some("user"));
    assert_eq!(sent[1].header("x-initiator"), Some("agent"));
    assert_eq!(sent[1].header("authorization"), Some("Bearer test-key"));
    assert_eq!(sent[1].header("copilot-vision-request"), None);
    assert_eq!(sent[1].body["messages"][2]["reasoning_opaque"], "sealed");
}

#[tokio::test]
async fn cloudflares_gateway_keeps_its_key_apart_from_the_providers() {
    for api in [
        "openai-completions",
        "anthropic-messages",
        "openai-responses",
    ] {
        let server = Server::start(vec![text_reply()]).await;
        let model = bundled(&any_of("cloudflare-ai-gateway", api), &server.base_url);
        collect(&support::client(), &model, &ask("x"), &no_retries(), None).await;
        let sent = &server.requests()[0];
        assert_eq!(
            sent.header("cf-aig-authorization"),
            Some("Bearer test-key"),
            "{api}"
        );
        assert_eq!(
            (sent.header("authorization"), sent.header("x-api-key")),
            (None, None),
            "{api}"
        );
    }
}

#[tokio::test]
async fn deepseek_always_sees_a_reasoning_field() {
    let first = sse(&[delta(json!({"content": "hi"})), finish("stop")]);
    let sent = round_trip(first, &any_of("deepseek", "openai-completions"), &[]).await;
    assert_eq!(sent[1].body["messages"][2]["reasoning_content"], "");
}

#[tokio::test]
async fn cache_hits_are_counted_wherever_the_host_puts_them() {
    let places = [
        json!({"prompt_tokens": 10, "completion_tokens": 1, "prompt_tokens_details": {"cached_tokens": 4, "cache_write_tokens": 3}}),
        json!({"prompt_tokens": 7, "completion_tokens": 1, "prompt_cache_hit_tokens": 4}),
        json!({"prompt_tokens": 7, "completion_tokens": 1, "cached_tokens": 4}),
    ];
    for (i, usage) in places.into_iter().enumerate() {
        let server = Server::start(vec![sse(&[
            delta(json!({"content": "x"})),
            json!({"id": "r1", "usage": usage, "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
        ])])
        .await;
        let model = bundled(&any_of("groq", "openai-completions"), &server.base_url);
        let events = collect(&support::client(), &model, &ask("x"), &no_retries(), None).await;
        let usage = &final_message(&events).usage;
        let written = if i == 0 { 3 } else { 0 };
        assert_eq!(
            (usage.input, usage.cache_read, usage.cache_write),
            (3, 4, written)
        );
    }
}

#[tokio::test]
async fn a_turn_the_network_cut_is_a_provider_error() {
    let server = Server::start(vec![sse(&[
        delta(json!({"content": "par"})),
        finish("network_error"),
    ])])
    .await;
    let model = bundled(&any_of("groq", "openai-completions"), &server.base_url);
    let events = collect(&support::client(), &model, &ask("x"), &no_retries(), None).await;
    assert!(matches!(
        final_message(&events).stop_reason,
        StopReason::Failed(AiError::Provider { .. })
    ));
}

#[tokio::test]
async fn a_conversation_names_itself_only_where_the_host_asks() {
    let cases = [
        ("openrouter", "openai-completions", &["x-session-id"][..]),
        ("opencode", "openai-completions", &["x-opencode-session"]),
        ("opencode", "anthropic-messages", &["x-opencode-session"]),
        ("fireworks", "anthropic-messages", &["x-session-affinity"]),
        ("groq", "openai-completions", &[]),
        ("anthropic", "anthropic-messages", &[]),
    ];
    let all = [
        "x-session-id",
        "x-opencode-session",
        "x-session-affinity",
        "session_id",
    ];
    for (provider, api, expected) in cases {
        let server = Server::start(vec![text_reply()]).await;
        let model = bundled(&any_of(provider, api), &server.base_url);
        let options = Options {
            session: Some("run-7".into()),
            ..no_retries()
        };
        collect(&support::client(), &model, &ask("x"), &options, None).await;
        let sent = &server.requests()[0];
        let named: Vec<&str> = all
            .into_iter()
            .filter(|name| sent.header(name) == Some("run-7"))
            .collect();
        assert_eq!(named, expected, "{provider} {api}");
    }
}

#[tokio::test]
async fn an_unsigned_thought_goes_back_as_a_thought_only_where_it_is_taken() {
    let block = |event: Value| {
        format!(
            "event: {}\ndata: {event}\n\n",
            event["type"].as_str().unwrap()
        )
    };
    let reply = || {
        let events = [
            json!({"type": "message_start", "message": {"id": "m", "usage": {"input_tokens": 1}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "hm"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 1}}),
            json!({"type": "message_stop"}),
        ];
        Reply::Stream(events.into_iter().map(block).collect())
    };
    let catalog = Catalog::load("").unwrap();
    for (takes, expected) in [
        (
            true,
            json!([{"type": "thinking", "thinking": "hm", "signature": ""}]),
        ),
        (false, json!([{"type": "text", "text": "hm"}])),
    ] {
        let model = catalog
            .models()
            .find(|m| {
                m.api.as_str() == "anthropic-messages" && m.compat.allow_empty_signature == takes
            })
            .unwrap();
        let name = format!("{}/{}", model.provider, model.id);
        let sent = round_trip(reply(), &name, &[]).await;
        assert_eq!(sent[1].body["messages"][1]["content"], expected, "{name}");
    }
}

/// Every `cache_control` or `cachePoint` in `value`, as paths.
fn cache_marks(value: &Value, at: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if key == "cache_control" || key == "cachePoint" {
                    found.push(at.to_owned());
                }
                cache_marks(value, &format!("{at}/{key}"), found);
            }
        }
        Value::Array(items) => {
            for (i, value) in items.iter().enumerate() {
                cache_marks(value, &format!("{at}/{i}"), found);
            }
        }
        _ => {}
    }
}

#[tokio::test]
async fn a_conversation_asks_for_its_prefix_to_be_cached_and_a_single_question_does_not() {
    let claude = "anthropic/claude-opus-5-5";
    let catalog = Catalog::load("").unwrap();
    let find = |test: &dyn Fn(&Model) -> bool| {
        let model = catalog.models().find(|m| test(m)).unwrap();
        format!("{}/{}", model.provider, model.id)
    };
    let routed = find(&|m| m.compat.cache_control);
    let fireworks = find(&|m| m.compat.cache_control_on_tools == Some(false));
    let bedrock_claude =
        find(&|m| m.provider.0 == "amazon-bedrock" && m.id.contains("claude-opus-5"));
    let messages = "/messages/0/content/0";
    for (name, expected) in [
        (claude, &[messages, "/system/0", "/tools/0"][..]),
        (&fireworks, &[messages, "/system/0"]),
        (&routed, &[messages, "/messages/1/content/0", "/tools/0"]),
        (&any_of("groq", "openai-completions"), &[]),
        (&bedrock_claude, &["/messages/0/content/1", "/system/1"]),
        (
            &find(&|m| {
                m.provider.0 == "amazon-bedrock"
                    && !m.id.contains("claude")
                    && !m.name.contains("Claude")
            }),
            &[],
        ),
    ] {
        for session in [Some("run-7".to_owned()), None] {
            let expected = if session.is_some() { expected } else { &[] };
            let refuse = Reply::Status {
                code: 400,
                headers: Vec::new(),
                body: "{}".into(),
            };
            let server = Server::start(vec![refuse]).await;
            let options = Options {
                session,
                ..no_retries()
            };
            let model = bundled(name, &server.base_url);
            collect(&support::client(), &model, &ask("x"), &options, None).await;
            let mut found = Vec::new();
            cache_marks(&server.requests()[0].body, "", &mut found);
            found.sort();
            assert_eq!(found, expected, "{name}");
        }
    }
}

#[tokio::test]
async fn every_bundled_model_of_both_protocols_reaches_its_host() {
    let catalog = Catalog::load("").unwrap();
    let client = support::client();
    let mut sent = 0;
    for (api, path) in [
        ("openai-completions", "/chat/completions"),
        ("anthropic-messages", "/v1/messages"),
    ] {
        for model in catalog.models().filter(|m| m.api.as_str() == api) {
            let server = Server::start(vec![Reply::Status {
                code: 400,
                headers: Vec::new(),
                body: "{}".into(),
            }])
            .await;
            let options = Options {
                thinking: model.thinking.iter().max().copied(),
                ..no_retries()
            };
            collect(
                &client,
                &at(model, &server.base_url),
                &ask("x"),
                &options,
                None,
            )
            .await;
            let request = &server.requests()[0];
            assert_eq!(
                (request.path.as_str(), &request.body["model"]),
                (path, &json!(model.id))
            );
            sent += 1;
        }
    }
    assert_eq!(sent, 1238);
}
