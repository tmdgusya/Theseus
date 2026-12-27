//! Runs of hundreds of turns: no limit but the one somebody set, and a transcript that outgrows
//! what the model can take.

use std::convert::Infallible;
use std::future::Future;
use std::sync::{Arc, Mutex};

use serde_json::json;
use theseus_ai::{
    AiError, Api, ApiId, CancellationToken, Client, Context, EventStream, Message, MockApi,
    MockEnd, MockTurn, Model, Options, UserContent,
};
use theseus_loop::{
    Agent, Config, Entry, Executed, Executor, Exit, RunCall, RunOutput, StopReason, TurnLimit,
};

/// Runs every script by returning `long` bytes, or concludes.
struct Reads {
    long: usize,
}

impl Executor for Reads {
    type Error = Infallible;

    fn execute(
        &mut self,
        call: &RunCall,
        _: &CancellationToken,
    ) -> impl Future<Output = Result<Executed, Infallible>> {
        let output = RunOutput {
            reference: Some(format!("exec/{}", call.id)),
            value: json!("x".repeat(self.long)),
            console: Vec::new(),
            error: None,
            exits: Vec::new(),
            concludes: call.code == "conclude",
        };
        async move { Ok(Executed::Finished(output)) }
    }
}

/// A provider that counts for itself, a token to every `bytes` bytes, and refuses what is more
/// than the model takes.
struct Strict {
    plays: Arc<MockApi>,
    refuses: Arc<MockApi>,
    bytes: usize,
    refused: Mutex<usize>,
}

impl Strict {
    fn new(turns: Vec<MockTurn>, bytes: usize) -> Arc<Strict> {
        Arc::new(Strict {
            plays: MockApi::new(turns),
            refuses: MockApi::new([]),
            bytes,
            refused: Mutex::new(0),
        })
    }

    fn refused(&self) -> usize {
        *self.refused.lock().unwrap()
    }
}

impl Api for Strict {
    fn id(&self) -> ApiId {
        ApiId::MOCK
    }

    fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: &Options,
        cancel: CancellationToken,
    ) -> EventStream {
        let size = serde_json::to_string(context).unwrap().len() / self.bytes;
        let most = (model.context_window - model.max_output) as usize;
        if size <= most {
            return self.plays.stream(model, context, options, cancel);
        }
        *self.refused.lock().unwrap() += 1;
        self.refuses
            .push(MockTurn::new().end(MockEnd::Reject(AiError::Http {
                status: 400,
                message: format!("prompt is too long: {size} tokens > {most} maximum").into(),
            })));
        self.refuses.stream(model, context, options, cancel)
    }
}

/// `n` turns with a script each, then the report.
fn turns(n: usize) -> Vec<MockTurn> {
    let step = |i: usize| {
        MockTurn::new()
            .text(format!("Step {i} is done."))
            .tool_call(format!("c{i}"), "run", json!({ "code": "read" }))
    };
    let end = MockTurn::new().tool_call("last", "run", json!({ "code": "conclude" }));
    (1..=n).map(step).chain([end]).collect()
}

fn small() -> Model {
    Model {
        context_window: 40_000,
        max_output: 8_000,
        ..MockApi::model()
    }
}

fn agent(api: Arc<Strict>, model: Model, change: impl FnOnce(&mut Config)) -> Agent {
    let mut config = Config::new("You are a test.", "");
    change(&mut config);
    Agent::new(Client::new().with(api), model, config)
}

fn answers(transcript: &[Entry]) -> usize {
    let answer = |e: &&Entry| matches!(e, Entry::Message(Message::Assistant(_)));
    transcript.iter().filter(answer).count()
}

#[tokio::test(flavor = "current_thread")]
async fn without_a_limit_a_run_goes_on_until_the_model_finishes() {
    let api = Strict::new(turns(700), 4);
    let mut transcript = Vec::new();
    let out = agent(api.clone(), MockApi::model(), |_| {})
        .run(&mut transcript, &mut Reads { long: 100 }, "go")
        .await
        .unwrap();
    assert!(matches!(
        out.exit,
        Exit::Ended(StopReason::Concluded { .. })
    ));
    assert_eq!(answers(&transcript), 701);
    // all of it had room, so all of it was sent
    let last = &api.plays.requests()[700];
    assert_eq!(last.messages.len(), 1 + 2 * 700);
}

#[tokio::test(flavor = "current_thread")]
async fn a_run_goes_on_past_what_its_model_can_take_at_once() {
    // a provider that counts less than this crate guesses, and one that counts more
    for (bytes, refusals) in [(4, 0..1), (2, 1..6)] {
        let api = Strict::new(turns(250), bytes);
        let mut transcript = Vec::new();
        let mut agent = agent(api.clone(), small(), |_| {});
        let out = agent
            .run(&mut transcript, &mut Reads { long: 1500 }, "Do it all.")
            .await
            .unwrap();
        assert!(
            matches!(out.exit, Exit::Ended(StopReason::Concluded { .. })),
            "{:?}",
            out.exit
        );
        assert_eq!(answers(&transcript), 251, "nothing of it is lost");
        assert_eq!(transcript.len(), 1 + 2 * 251 + 1);
        assert!(refusals.contains(&api.refused()), "{}", api.refused());
        let last = &api.plays.requests()[250];
        let Message::User { content } = &last.messages[0] else {
            panic!("it begins with what was asked");
        };
        let texts: Vec<&str> = content
            .iter()
            .map(|c| match c {
                UserContent::Text { text } => text.as_str(),
                UserContent::Image { .. } => "",
            })
            .collect();
        assert_eq!(texts[0], "Do it all.");
        assert!(texts[1].contains("steps are not shown to you any more"));
        assert!(texts[1].contains("Step 2"), "{}", texts[1]);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn what_can_never_fit_ends_the_run_with_the_providers_words() {
    let api = Strict::new(turns(3), 3);
    let mut transcript = Vec::new();
    let out = agent(api.clone(), small(), |_| {})
        .run(
            &mut transcript,
            &mut Reads { long: 1 },
            "x".repeat(200_000).as_str(),
        )
        .await
        .unwrap();
    let Exit::Ended(StopReason::Error { error }) = out.exit else {
        panic!("{:?}", out.exit);
    };
    assert!(error.is_too_long(), "{error}");
    assert_eq!(api.refused(), 1, "there was nothing to leave out");
}

/// A run that ended at a limit is taken up by another: it keeps what was done, begins with words
/// of its own, and counts its own turns only.
#[tokio::test(flavor = "current_thread")]
async fn a_run_that_goes_on_from_another_counts_only_its_own_turns() {
    let limit = |turns| {
        Some(TurnLimit {
            turns,
            set_by: "a test".into(),
        })
    };
    let ended = |turns| {
        Exit::Ended(StopReason::Budget {
            turns,
            spend: None,
            set_by: Some("a test".into()),
        })
    };
    let mut first = Vec::new();
    let out = agent(Strict::new(turns(9), 4), MockApi::model(), |c| {
        c.turn_limit = limit(4);
    })
    .run(&mut first, &mut Reads { long: 1 }, "go")
    .await
    .unwrap();
    assert_eq!(out.exit, ended(4));
    first.pop(); // its end stays behind

    let trunk = first.len();
    let mut second = first.clone();
    let api = Strict::new(turns(9), 4);
    let mut agent = agent(api.clone(), MockApi::model(), |c| {
        (c.turn_limit, c.goes_on_from) = (limit(4), trunk);
    });
    let out = agent
        .run(&mut second, &mut Reads { long: 1 }, "go on")
        .await
        .unwrap();
    assert_eq!(out.exit, ended(4), "four more, as if there had been none");
    assert_eq!(second[..trunk], first);
    assert_eq!(second[trunk], Entry::Message(Message::user("go on")));
    let asked = &api.plays.requests()[0].messages;
    assert_eq!(asked.len(), trunk + 1, "it is shown what was done");

    // resumed, it is not told to go on once more
    let out = agent
        .run(&mut second, &mut Reads { long: 1 }, "go on")
        .await
        .unwrap();
    assert_eq!(out.exit, ended(4));
    assert_eq!(api.plays.requests().len(), 4);
}
