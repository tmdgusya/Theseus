//! Live smoke test against real providers. Ignored by default; it costs money.
//!
//! ```sh
//! ANTHROPIC_API_KEY=... AI_LIVE_ANTHROPIC_MODEL=<model id> \
//! OPENAI_API_KEY=... AI_LIVE_OPENAI_MODEL=<model id> \
//!   cargo test -p theseus-ai --test live -- --ignored --nocapture
//! ```
//! A provider runs only when both its key and its model variable are set.

mod support;

use theseus_ai::{CancellationToken, Catalog, Client, Message, Options, StopReason};

#[tokio::test]
#[ignore = "calls real provider APIs; needs keys and AI_LIVE_*_MODEL"]
async fn tool_round_trip_against_real_providers() {
    let client = Client::new();
    let mut ran = 0;
    for (provider, model_var, key_var) in [
        ("anthropic", "AI_LIVE_ANTHROPIC_MODEL", "ANTHROPIC_API_KEY"),
        ("openai", "AI_LIVE_OPENAI_MODEL", "OPENAI_API_KEY"),
    ] {
        let (Ok(model_id), Ok(_)) = (std::env::var(model_var), std::env::var(key_var)) else {
            eprintln!("skipping {provider}: set {model_var} and {key_var}");
            continue;
        };
        let layer = format!(
            "[providers.{provider}.models.\"{model_id}\"]\ncontext_window = 100000\nmax_output = 2048"
        );
        let catalog = Catalog::from_toml(&[Catalog::BUILTIN, &layer]).unwrap();
        let model = catalog.resolve(&format!("{provider}/{model_id}")).unwrap();
        let mut context =
            support::ask("Use the run tool to compute 21 * 2, then tell me the result.");
        let options = Options::default();

        let first = client
            .complete(model, &context, &options, CancellationToken::new())
            .await;
        assert_eq!(
            first.stop_reason,
            StopReason::ToolUse,
            "{provider}: {first:#?}"
        );
        let call = first.tool_calls().next().unwrap().clone();
        assert_eq!(call.name, "run");
        context.messages.push(Message::Assistant(first));
        context
            .messages
            .push(Message::tool_result(&call, "42", false));

        let second = client
            .complete(model, &context, &options, CancellationToken::new())
            .await;
        assert_eq!(
            second.stop_reason,
            StopReason::Stop,
            "{provider}: {second:#?}"
        );
        assert!(
            second.text().contains("42"),
            "{provider}: {}",
            second.text()
        );
        eprintln!("{provider}/{model_id}: ok, usage {:?}", second.usage);
        ran += 1;
    }
    eprintln!("{ran} provider(s) exercised");
}
