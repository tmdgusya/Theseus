//! The Google adapters through a local server: Gemini API, Vertex AI and Interactions, and the
//! Application Default Credentials that key Vertex.

mod support;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use futures_util::future::join_all;
use serde_json::{Value, json};
use support::{
    Recorded, Reply, Server, ask, collect, final_message, fixture, no_retries, run_tool,
};
use theseus_ai::{
    AiError, AssistantContent, AssistantMessage, CancellationToken, Catalog, Client, Context,
    Credential, Keyring, Message, Model, Options, Secret, Standing, StopReason, StreamEvent,
    ThinkingLevel, UserContent,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const GEMINI: &str = "google-generative-ai";
const VERTEX: &str = "google-vertex";
const INTERACTIONS: &str = "google-interactions";
const CALL_SIGNATURE: &str = "c2lnbmF0dXJlLW9mLXRoZS1jYWxs";
const TEXT_SIGNATURE: &str = "c2lnbmF0dXJlX29m-3RoZS10ZXh0";
const UNSIGNED: &str = "skip_thought_signature_validator";

/// The models under test, by provider named as its api. All speak to `base_url`.
fn model(base_url: &str, name: &str) -> Model {
    let record = r#"
        context_window = 200000
        max_output = 8192
        input = ["text", "image"]
        thinking = ["low", "medium", "high"]
        compat = { thinking_format = "level" }
        pricing = { input = 3.0, output = 15.0, cache_read = 0.3 }
    "#;
    let toml = format!(
        r#"
        [providers.google-generative-ai]
        api = "google-generative-ai"
        base_url = "{base_url}/v1beta"
        api_key = "test-google-key"
        [providers.google-generative-ai.models."gemini-3-test"]
        {record}
        [providers.google-generative-ai.models."gemini-3-other"]
        {record}
        [providers.google-generative-ai.models."gemini-2.5-flash"]
        {record}

        [providers.google-vertex]
        api = "google-vertex"
        base_url = "{base_url}"
        auth = "gcp"
        key_env = ["GOOGLE_CLOUD_API_KEY"]
        [providers.google-vertex.models."gemini-3-test"]
        {record}

        [providers.google-interactions]
        api = "google-interactions"
        base_url = "{base_url}/v1beta"
        api_key = "test-ultra-key"
        [providers.google-interactions.models."gemini-3-test"]
        {record}
        "#
    );
    Catalog::from_toml(&[&toml])
        .unwrap()
        .resolve(name)
        .unwrap()
        .clone()
}

/// A client whose Vertex key comes from a fake environment.
fn client() -> Client {
    Client::with_keyring(Arc::new(Keyring::with_env(|name| {
        (name == "GOOGLE_CLOUD_API_KEY").then(|| "test-vertex-key".to_owned())
    })))
}

async fn run(
    api: &str,
    reply: Reply,
    context: &Context,
    options: &Options,
    cancel_after: Option<usize>,
) -> (Vec<StreamEvent>, Vec<Recorded>) {
    let server = Server::start(vec![reply]).await;
    let model = model(&server.base_url, &format!("{api}/gemini-3-test"));
    let events = collect(&client(), &model, context, options, cancel_after).await;
    (events, server.requests())
}

async fn play(api: &str, file: &str) -> Vec<StreamEvent> {
    let reply = Reply::Stream(fixture(api, file));
    run(api, reply, &ask("What is 1 + 1?"), &no_retries(), None)
        .await
        .0
}

/// The body of the request that sends `messages` to the model called `name`.
async fn sent(name: &str, messages: Vec<Message>) -> Value {
    let api = name.split('/').next().unwrap();
    let server = Server::start(vec![Reply::Stream(fixture(api, "text.sse"))]).await;
    let model = model(&server.base_url, name);
    let context = Context {
        messages,
        ..Context::default()
    };
    // The transcript is stored between turns; replay must work from the stored form.
    let context: Context = serde_json::from_str(&serde_json::to_string(&context).unwrap()).unwrap();
    let events = collect(&client(), &model, &context, &no_retries(), None).await;
    assert!(
        matches!(events.last(), Some(StreamEvent::Done { .. })),
        "{events:?}"
    );
    server.requests().remove(0).body
}

fn text(text: &str) -> AssistantContent {
    AssistantContent::Text {
        text: text.into(),
        opaque: None,
    }
}

fn thinking(text: &str, opaque: Value) -> AssistantContent {
    AssistantContent::Thinking {
        text: text.into(),
        opaque: Some(opaque),
    }
}

fn error(events: &[StreamEvent]) -> &AiError {
    match events.last() {
        Some(StreamEvent::Error { error, .. }) => error,
        other => panic!("expected an error, got {other:?}"),
    }
}

/// A turn, then the results of its calls.
fn answered(turn: &AssistantMessage, results: &[&str]) -> Vec<Message> {
    let mut messages = vec![
        Message::user("What is 1 + 1?"),
        Message::Assistant(turn.clone()),
    ];
    messages.extend(
        turn.tool_calls()
            .zip(results)
            .map(|(call, result)| Message::tool_result(call, *result, false)),
    );
    messages
}

#[tokio::test]
async fn text_streams_with_usage_and_cost() {
    for api in [GEMINI, VERTEX, INTERACTIONS] {
        let events = play(api, "text.sse").await;
        let deltas: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                StreamEvent::TextDelta { delta, .. } => Some(delta.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(deltas, ["Hello", ", world"], "{api}");
        let message = final_message(&events);
        assert_eq!(message.text(), "Hello, world", "{api}");
        assert_eq!(message.stop_reason, StopReason::Stop, "{api}");
        let usage = &message.usage;
        assert_eq!(
            (usage.input, usage.cache_read, usage.output),
            (8, 4, 5),
            "{api}: cached tokens leave the input, thoughts join the output"
        );
        let expected = (8.0 * 3.0 + 5.0 * 15.0 + 4.0 * 0.3) / 1_000_000.0;
        assert!((usage.cost.total - expected).abs() < 1e-12, "{api}");
        let id = if api == INTERACTIONS {
            "int_1"
        } else {
            "resp_1"
        };
        assert_eq!(message.response_id.as_deref(), Some(id), "{api}");
    }
}

#[tokio::test]
async fn requests_carry_url_key_and_body() {
    let options = Options {
        thinking: Some(ThinkingLevel::High),
        max_output: Some(500),
        stop: vec!["END".into()],
        ..no_retries()
    };
    let parameters = run_tool().parameters;
    for (api, path, key) in [
        (
            GEMINI,
            "/v1beta/models/gemini-3-test:streamGenerateContent?alt=sse",
            "test-google-key",
        ),
        (
            VERTEX,
            "/v1/publishers/google/models/gemini-3-test:streamGenerateContent?alt=sse",
            "test-vertex-key",
        ),
    ] {
        let reply = Reply::Stream(fixture(api, "text.sse"));
        let (_, requests) = run(api, reply, &ask("What is 1 + 1?"), &options, None).await;
        let [request] = requests.as_slice() else {
            panic!("expected one request, got {requests:?}")
        };
        assert_eq!(request.path, path);
        assert_eq!(request.header("x-goog-api-key"), Some(key));
        assert_eq!(request.header("authorization"), None);
        assert_eq!(
            request.body,
            json!({
                "contents": [{"role": "user", "parts": [{"text": "What is 1 + 1?"}]}],
                "systemInstruction": {"role": "user", "parts": [{"text": "You are terse."}]},
                "tools": [{"functionDeclarations": [{
                    "name": "run",
                    "description": "Run a script and return its result.",
                    "parametersJsonSchema": parameters,
                }]}],
                "generationConfig": {
                    "maxOutputTokens": 500,
                    "stopSequences": ["END"],
                    "thinkingConfig": {"thinkingLevel": "HIGH", "includeThoughts": true},
                },
            })
        );
    }

    let reply = Reply::Stream(fixture(INTERACTIONS, "text.sse"));
    let (_, requests) = run(INTERACTIONS, reply, &ask("What is 1 + 1?"), &options, None).await;
    assert_eq!(requests[0].path, "/v1beta/interactions:createPerUserQuota");
    assert_eq!(requests[0].header("x-goog-api-key"), Some("test-ultra-key"));
    assert_eq!(
        requests[0].body,
        json!({
            "model": "gemini-3-test",
            "store": false,
            "stream": true,
            "input": [{"type": "user_input", "content": [{"type": "text", "text": "What is 1 + 1?"}]}],
            "system_instruction": "You are terse.",
            "tools": [{
                "type": "function",
                "name": "run",
                "description": "Run a script and return its result.",
                "parameters": parameters,
            }],
            "generation_config": {
                "thinking_level": "high",
                "thinking_summaries": "auto",
                "max_output_tokens": 500,
                "stop_sequences": ["END"],
            },
        })
    );
}

#[tokio::test]
async fn gemini_signatures_return_to_their_own_model_only() {
    let events = play(GEMINI, "thinking_tool_call.sse").await;
    let turn = final_message(&events).clone();
    assert_eq!(turn.stop_reason, StopReason::ToolUse);
    assert_eq!(
        turn.content[..2],
        [
            thinking("Let me think.", json!({"thought": true})),
            text("I'll compute it."),
        ]
    );
    let call = turn.tool_calls().next().unwrap();
    assert_eq!(
        (call.id.0.as_str(), call.name.as_str(), &call.arguments),
        ("fc_run_1", "run", &json!({"code": "1 + 1"}))
    );
    assert_eq!(
        call.opaque,
        Some(json!({"thoughtSignature": CALL_SIGNATURE}))
    );

    let own = sent(&format!("{GEMINI}/gemini-3-test"), answered(&turn, &["2"])).await;
    assert_eq!(
        own["contents"].as_array().unwrap()[1..],
        [
            json!({"role": "model", "parts": [
                {"thought": true, "text": "Let me think."},
                {"text": "I'll compute it."},
                {
                    "functionCall": {"id": "fc_run_1", "name": "run", "args": {"code": "1 + 1"}},
                    "thoughtSignature": CALL_SIGNATURE,
                },
            ]}),
            json!({"role": "user", "parts": [
                {"functionResponse": {"id": "fc_run_1", "name": "run", "response": {"output": "2"}}},
            ]}),
        ]
    );

    for name in [
        format!("{GEMINI}/gemini-3-other"),
        format!("{VERTEX}/gemini-3-test"),
        format!("{INTERACTIONS}/gemini-3-test"),
    ] {
        let other = sent(&name, answered(&turn, &["2"])).await.to_string();
        assert!(!other.contains(CALL_SIGNATURE), "{name}: {other}");
        assert!(!other.contains("\"thought\":true"), "{name}: {other}");
        assert!(other.contains("fc_run_1"), "{name}: {other}");
        assert_eq!(other.contains(UNSIGNED), name.starts_with(INTERACTIONS));
    }

    // Gemini 2.5 pairs calls and results by order, and rejects ids.
    let old = sent(
        &format!("{GEMINI}/gemini-2.5-flash"),
        answered(&turn, &["2"]),
    )
    .await;
    assert!(!old.to_string().contains("fc_run_1"), "{old}");
}

#[tokio::test]
async fn a_signature_on_text_goes_back_on_that_text() {
    let turn = final_message(&play(GEMINI, "text.sse").await).clone();
    assert_eq!(
        turn.content,
        [AssistantContent::Text {
            text: "Hello, world".into(),
            opaque: Some(json!({"thoughtSignature": TEXT_SIGNATURE})),
        }]
    );
    let messages = vec![
        Message::user("Hi"),
        Message::Assistant(turn),
        Message::user("Again"),
    ];
    let own = sent(&format!("{GEMINI}/gemini-3-test"), messages.clone()).await;
    assert_eq!(
        own["contents"][1],
        json!({"role": "model", "parts": [
            {"text": "Hello, world", "thoughtSignature": TEXT_SIGNATURE},
        ]})
    );
    let other = sent(&format!("{GEMINI}/gemini-3-other"), messages).await;
    assert_eq!(
        other["contents"][1],
        json!({"role": "model", "parts": [{"text": "Hello, world"}]})
    );
}

#[tokio::test]
async fn parallel_calls_get_ids_of_their_own_and_answer_in_one_turn() {
    let turn = final_message(&play(GEMINI, "parallel_tool_calls.sse").await).clone();
    assert_eq!(turn.stop_reason, StopReason::ToolUse);
    let calls: Vec<_> = turn.tool_calls().collect();
    let ids: Vec<&str> = calls.iter().map(|call| call.id.0.as_str()).collect();
    assert_eq!(ids[0], "fc_a");
    assert!(
        ids[1].starts_with("run_") && ids[2].starts_with("run_") && ids[1] != ids[2],
        "a repeated and a missing id are replaced: {ids:?}"
    );
    assert_eq!(calls[1].arguments, json!({"code": "2"}));
    assert_eq!((&calls[2].arguments, &calls[1].opaque), (&json!({}), &None));

    let own = sent(
        &format!("{GEMINI}/gemini-3-test"),
        answered(&turn, &["1", "2", "3"]),
    )
    .await;
    let contents = own["contents"].as_array().unwrap();
    assert_eq!(contents.len(), 3, "{own:#}");
    let parts = contents[1]["parts"].as_array().unwrap();
    assert_eq!(parts[0]["thoughtSignature"], CALL_SIGNATURE);
    assert_eq!(parts[1].get("thoughtSignature"), None);
    let answers: Vec<&str> = contents[2]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part["functionResponse"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(answers, ids);
}

#[tokio::test]
async fn images_in_tool_results_go_where_the_model_takes_them() {
    let turn = final_message(&play(GEMINI, "thinking_tool_call.sse").await).clone();
    let call = turn.tool_calls().next().unwrap().clone();
    let image = UserContent::Image {
        mime_type: "image/png".into(),
        data: "aW1n".into(),
    };
    let messages = vec![
        Message::user("Look"),
        Message::Assistant(turn),
        Message::ToolResult {
            call_id: call.id,
            tool: call.name,
            content: vec![image],
            is_error: true,
        },
    ];
    let inline = json!({"inlineData": {"mimeType": "image/png", "data": "aW1n"}});
    let answer = json!({"error": "(see attached image)"});

    let new = sent(&format!("{GEMINI}/gemini-3-test"), messages.clone()).await;
    assert_eq!(
        new["contents"][2]["parts"],
        json!([{"functionResponse": {
            "id": "fc_run_1", "name": "run", "response": answer, "parts": [inline],
        }}])
    );
    let old = sent(&format!("{GEMINI}/gemini-2.5-flash"), messages.clone()).await;
    assert_eq!(
        old["contents"].as_array().unwrap()[2..],
        [
            json!({"role": "user", "parts": [{"functionResponse": {"name": "run", "response": answer}}]}),
            json!({"role": "user", "parts": [{"text": "Tool result image:"}, inline]}),
        ]
    );
    let steps = sent(&format!("{INTERACTIONS}/gemini-3-test"), messages).await;
    assert_eq!(
        steps["input"].as_array().unwrap().last().unwrap(),
        &json!({
            "type": "function_result",
            "call_id": "fc_run_1",
            "name": "run",
            "result": [{"type": "image", "mime_type": "image/png", "data": "aW1n"}],
            "is_error": true,
        })
    );
}

#[tokio::test]
async fn interactions_replays_its_steps() {
    let turn = final_message(&play(INTERACTIONS, "thinking_tool_call.sse").await).clone();
    assert_eq!(turn.stop_reason, StopReason::ToolUse);
    assert_eq!(
        turn.content[..2],
        [
            thinking("Let me think.", json!({"signature": "c2lnbmVk"})),
            text("I'll compute it."),
        ]
    );
    let own = sent(
        &format!("{INTERACTIONS}/gemini-3-test"),
        answered(&turn, &["2"]),
    )
    .await;
    assert_eq!(
        own["input"].as_array().unwrap()[1..],
        [
            json!({
                "type": "thought",
                "signature": "c2lnbmVk",
                "summary": [{"type": "text", "text": "Let me think."}],
            }),
            json!({"type": "model_output", "content": [{"type": "text", "text": "I'll compute it."}]}),
            json!({"type": "function_call", "id": "fc_run_1", "name": "run", "arguments": {"code": "1 + 1"}}),
            json!({"type": "function_result", "call_id": "fc_run_1", "name": "run", "result": "2"}),
        ]
    );
    let other = sent(&format!("{GEMINI}/gemini-3-test"), answered(&turn, &["2"])).await;
    assert!(!other.to_string().contains("c2lnbmVk"), "{other}");

    let parallel = final_message(&play(INTERACTIONS, "parallel_tool_calls.sse").await).clone();
    let calls: Vec<(&str, &Value)> = parallel
        .tool_calls()
        .map(|call| (call.id.0.as_str(), &call.arguments))
        .collect();
    assert_eq!(
        calls,
        [
            ("fc_a", &json!({"code": "1"})),
            ("fc_b", &json!({"code": "2"}))
        ]
    );
}

#[tokio::test]
async fn turns_that_do_not_complete_say_why() {
    let provider = |message: &str| AiError::Provider {
        message: message.into(),
    };
    let overloaded = provider("The model is overloaded.");
    for (api, file, expected, kept) in [
        (GEMINI, "refusal.sse", AiError::Refusal, "I can't"),
        (GEMINI, "prompt_blocked.sse", AiError::Refusal, ""),
        (
            GEMINI,
            "malformed_call.sse",
            provider("the model stopped with MALFORMED_FUNCTION_CALL"),
            "Partial",
        ),
        (GEMINI, "stream_error.sse", overloaded.clone(), "Partial"),
        (INTERACTIONS, "stream_error.sse", overloaded, "Partial"),
        (
            INTERACTIONS,
            "failed.sse",
            provider("the interaction ended as failed"),
            "Partial",
        ),
    ] {
        let events = play(api, file).await;
        assert_eq!(error(&events), &expected, "{api} {file}");
        assert_eq!(final_message(&events).text(), kept, "{api} {file}");
    }
    for api in [GEMINI, INTERACTIONS] {
        let events = play(api, "cut_off.sse").await;
        assert!(
            matches!(error(&events), AiError::Protocol { .. }),
            "{api}: {events:?}"
        );
    }
    let events = play(GEMINI, "max_tokens.sse").await;
    assert_eq!(final_message(&events).stop_reason, StopReason::Length);
}

#[tokio::test]
async fn cancelling_ends_the_stream() {
    for api in [GEMINI, INTERACTIONS] {
        let reply = Reply::Hang(fixture(api, "cut_off.sse"));
        let (events, _) = run(api, reply, &ask("Go on."), &no_retries(), Some(3)).await;
        assert_eq!(error(&events), &AiError::Aborted, "{api}");
        assert_eq!(final_message(&events).text(), "Hel", "{api}");
    }
}

/// A token endpoint. Answers each request after a moment with the next reply, the last one again
/// and again, and keeps the forms it was sent.
struct TokenServer {
    url: String,
    forms: Arc<Mutex<Vec<String>>>,
}

impl TokenServer {
    async fn start(replies: Vec<(u16, Value)>) -> TokenServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        let forms = Arc::new(Mutex::new(Vec::new()));
        let log = forms.clone();
        tokio::spawn(async move {
            for served in 0.. {
                let (mut socket, _) = listener.accept().await.unwrap();
                let (code, body) = replies[served.min(replies.len() - 1)].clone();
                let mut request = Vec::new();
                let mut chunk = [0u8; 4096];
                let form = loop {
                    let n = socket.read(&mut chunk).await.unwrap();
                    assert!(n > 0, "client closed early");
                    request.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    let Some((head, form)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length: ")?
                                .parse()
                                .ok()
                        })
                        .unwrap_or(0);
                    if form.len() == length {
                        break form.to_owned();
                    }
                };
                log.lock().unwrap().push(form);
                tokio::time::sleep(Duration::from_millis(30)).await;
                let body = body.to_string();
                let reply = format!(
                    "HTTP/1.1 {code} Status\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        TokenServer { url, forms }
    }

    fn forms(&self) -> Vec<String> {
        self.forms.lock().unwrap().clone()
    }
}

fn token(name: &str, expires_in: u64) -> (u16, Value) {
    let reply = json!({"access_token": name, "expires_in": expires_in, "token_type": "Bearer"});
    (200, reply)
}

fn form_field<'a>(form: &'a str, name: &str) -> &'a str {
    form.split('&')
        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("no {name}"))
}

/// A folder of credential files, gone when the test ends.
struct Files(PathBuf);

impl Files {
    fn new() -> Files {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "theseus-google-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(dir.join(".config/gcloud")).unwrap();
        Files(dir)
    }

    fn write(&self, name: &str, content: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, content).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn keyring(env: &[(&str, &str)]) -> Keyring {
    let env: Vec<(String, String)> = env
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    Keyring::with_env(move |name| {
        let (_, value) = env.iter().find(|(key, _)| key == name)?;
        Some(value.clone())
    })
}

fn user_file(token_url: &str) -> Value {
    json!({
        "type": "authorized_user",
        "client_id": "client-1",
        "client_secret": "very-secret-client",
        "refresh_token": "very-secret-refresh",
        "quota_project_id": "billed",
        "token_uri": token_url,
    })
}

#[tokio::test]
async fn a_service_account_signs_for_one_token_that_concurrent_requests_share() {
    let tokens = TokenServer::start(vec![token("ya29.service", 3600)]).await;
    let files = Files::new();
    let path = files.write(
        "account.json",
        &json!({
            "type": "service_account",
            "client_email": "robot@p1.iam.gserviceaccount.com",
            "private_key": fixture(VERTEX, "test_key.pem"),
            "token_uri": tokens.url,
        })
        .to_string(),
    );
    let env = [("GOOGLE_APPLICATION_CREDENTIALS", path.as_str())];
    let client = Client::with_keyring(Arc::new(keyring(&env)));
    let replies = (0..5).map(|_| Reply::Stream(fixture(VERTEX, "text.sse")));
    let server = Server::start(replies.collect()).await;
    let model = model(&server.base_url, "google-vertex/gemini-3-test");

    let (context, options) = (ask("Say hello."), no_retries());
    let streams = (0..4).map(|_| collect(&client, &model, &context, &options, None));
    for events in join_all(streams).await {
        assert_eq!(final_message(&events).text(), "Hello, world");
    }
    collect(&client, &model, &context, &options, None).await;
    for request in server.requests() {
        assert_eq!(request.header("authorization"), Some("Bearer ya29.service"));
        assert_eq!(request.header("x-goog-api-key"), None);
        assert_eq!(request.header("x-goog-user-project"), None);
    }
    let forms = tokens.forms();
    assert_eq!(forms.len(), 1, "five requests, one exchange");

    assert_eq!(
        form_field(&forms[0], "grant_type"),
        "urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer"
    );
    let jwt = form_field(&forms[0], "assertion");
    let (signed, signature) = jwt.rsplit_once('.').unwrap();
    let (header, claims) = signed.split_once('.').unwrap();
    let read = |part: &str| -> Value {
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
    };
    assert_eq!(read(header), json!({"alg": "RS256", "typ": "JWT"}));
    let claims = read(claims);
    let issued = claims["iat"].as_u64().unwrap();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    assert!(now.as_secs().abs_diff(issued) < 60, "{claims}");
    assert_eq!(
        claims,
        json!({
            "iss": "robot@p1.iam.gserviceaccount.com",
            "scope": "https://www.googleapis.com/auth/cloud-platform",
            "aud": tokens.url,
            "iat": issued,
            "exp": issued + 3600,
        })
    );
    let pem = fixture(VERTEX, "test_key.pem");
    let der: String = pem.lines().filter(|line| !line.starts_with('-')).collect();
    let key = ring::rsa::KeyPair::from_pkcs8(&STANDARD.decode(der).unwrap()).unwrap();
    ring::signature::UnparsedPublicKey::new(
        &ring::signature::RSA_PKCS1_2048_8192_SHA256,
        key.public(),
    )
    .verify(
        signed.as_bytes(),
        &URL_SAFE_NO_PAD.decode(signature).unwrap(),
    )
    .expect("the assertion is signed with the account's key");
}

#[tokio::test]
async fn a_user_file_is_refreshed_again_once_its_token_nears_its_end() {
    // The first token has less left than the margin, so the second request needs another.
    let tokens =
        TokenServer::start(vec![token("ya29.first", 60), token("ya29.second", 3600)]).await;
    let files = Files::new();
    files.write(
        ".config/gcloud/application_default_credentials.json",
        &user_file(&tokens.url).to_string(),
    );
    let home = files.0.to_str().unwrap();
    let keyring = keyring(&[("HOME", home), ("APPDATA", &format!("{home}/.config"))]);
    let model = model("http://unused", "google-vertex/gemini-3-test");
    for expected in ["ya29.first", "ya29.second", "ya29.second"] {
        let access = keyring
            .access(&model, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(access.credential, Credential::Bearer(Secret::new(expected)));
        assert_eq!(access.source, "gcloud application default credentials");
        assert_eq!(access.headers["x-goog-user-project"], "billed");
    }
    let forms = tokens.forms();
    assert_eq!(forms.len(), 2);
    assert_eq!(
        forms[0],
        "grant_type=refresh_token&client_id=client-1&client_secret=very-secret-client&refresh_token=very-secret-refresh"
    );
}

#[tokio::test]
async fn a_failed_exchange_is_typed_retried_when_it_may_pass_and_tells_no_secret() {
    let refused = json!({"error": "invalid_grant", "error_description": "Bad Request"});
    let tokens = TokenServer::start(vec![
        (400, refused),
        (503, json!({})),
        token("ya29.late", 3600),
    ])
    .await;
    let files = Files::new();
    let path = files.write("user.json", &user_file(&tokens.url).to_string());
    let keyring = keyring(&[("GOOGLE_APPLICATION_CREDENTIALS", &path)]);
    let model = model("http://unused", "google-vertex/gemini-3-test");

    let error = keyring
        .access(&model, &CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(
        error,
        AiError::Auth {
            message: "google token exchange: http 400 invalid_grant: Bad Request".into()
        }
    );
    let access = keyring
        .access(&model, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        access.credential,
        Credential::Bearer(Secret::new("ya29.late"))
    );
    assert!(!format!("{access:?}").contains("ya29"));
}

#[tokio::test]
async fn an_exchange_can_be_cancelled() {
    // Accepts connections in its backlog and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/token", silent.local_addr().unwrap());
    let files = Files::new();
    let path = files.write("user.json", &user_file(&url).to_string());
    let keyring = keyring(&[("GOOGLE_APPLICATION_CREDENTIALS", &path)]);
    let model = model("http://unused", "google-vertex/gemini-3-test");
    let cancel = CancellationToken::new();
    let (result, ()) = tokio::join!(keyring.access(&model, &cancel), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        cancel.cancel();
    });
    assert_eq!(result.unwrap_err(), AiError::Aborted);
}

#[tokio::test]
async fn unusable_credential_files_are_named_and_never_quoted() {
    let files = Files::new();
    let model = model("http://unused", "google-vertex/gemini-3-test");
    let secret = "very-secret-refresh";
    let mut foreign = user_file("http://unused");
    foreign["universe_domain"] = json!("other.example");
    let bad_key = json!({"type": "service_account", "client_email": "a@b", "private_key": secret});
    for (name, content) in [
        ("cut.json", format!("{{\"refresh_token\": \"{secret}\"")),
        (
            "kind.json",
            json!({"type": "external_account", "x": secret}).to_string(),
        ),
        (
            "partial.json",
            json!({"type": "authorized_user", "client_id": "c", "refresh_token": secret})
                .to_string(),
        ),
        ("foreign.json", foreign.to_string()),
        ("key.json", bad_key.to_string()),
    ] {
        let path = files.write(name, &content);
        let access = keyring(&[("GOOGLE_APPLICATION_CREDENTIALS", &path)])
            .access(&model, &CancellationToken::new())
            .await;
        let Err(AiError::Auth { message }) = access else {
            panic!("{name}: {access:?}")
        };
        assert!(!message.en().contains(secret), "{message:?}");
    }
    let missing = keyring(&[("GOOGLE_APPLICATION_CREDENTIALS", "/nowhere/adc.json")])
        .access(&model, &CancellationToken::new())
        .await;
    assert!(matches!(missing, Err(AiError::Auth { .. })), "{missing:?}");
}

#[test]
fn vertex_stands_ready_with_a_key_or_with_a_file_project_and_location() {
    let files = Files::new();
    let path = files.write("user.json", &user_file("http://unused").to_string());
    let bundled = Catalog::load("").unwrap();
    let vertex = bundled
        .providers()
        .find(|provider| provider.id.0 == "google-vertex")
        .unwrap();
    let file = ("GOOGLE_APPLICATION_CREDENTIALS", path.as_str());
    let project = ("GOOGLE_CLOUD_PROJECT", "p1");
    let location = ("GOOGLE_CLOUD_LOCATION", "global");
    let ready = |source: &str| {
        Ok(Standing::Ready {
            source: source.into(),
            stored: false,
        })
    };
    assert_eq!(
        keyring(&[("GOOGLE_CLOUD_API_KEY", "k")]).standing(vertex),
        ready("GOOGLE_CLOUD_API_KEY")
    );
    assert_eq!(
        keyring(&[file, project, location]).standing(vertex),
        ready("GOOGLE_APPLICATION_CREDENTIALS")
    );
    for env in [
        &[file, project][..],
        &[file, location],
        &[project, location],
    ] {
        assert!(
            matches!(keyring(env).standing(vertex), Ok(Standing::Missing { .. })),
            "{env:?}"
        );
    }
}
