//! The loop against a scripted model and a fake executor whose code is a tiny command language:
//! `throw`, `suspend`, `conclude`, `crash` (the executor fails, as a crash would), `abort` (the
//! user aborts while it runs), `conclude after more` (somebody says "more" while it runs);
//! anything else returns itself.

use std::cell::RefCell;
use std::convert::Infallible;
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;

use serde_json::{Value, json};
use theseus_ai::{AiError, CancellationToken, Client, Message, MockApi, MockEnd, MockTurn};
use theseus_loop::{
    Agent, Config, Entry, Executed, Executor, Exit, LoopEvent, RunCall, RunOutput, StopReason,
    ToolError, Transcript, TurnLimit,
};

#[derive(Default)]
struct Fake {
    /// Call ids in the order they reached the executor.
    seen: Vec<String>,
    abort: Option<CancellationToken>,
    said: Said,
}

/// What somebody has said to the run and it has not heard.
type Said = Rc<RefCell<Vec<&'static str>>>;

/// A transcript that hands over what was said.
struct Told {
    entries: Vec<Entry>,
    said: Said,
}

impl Told {
    fn hears(said: &Said) -> Told {
        Told {
            entries: Vec::new(),
            said: said.clone(),
        }
    }
}

impl Transcript for Told {
    type Error = Infallible;

    fn load(&self) -> Result<Vec<Entry>, Infallible> {
        Ok(self.entries.clone())
    }

    fn append(&mut self, entries: &[Entry]) -> Result<(), Infallible> {
        Transcript::append(&mut self.entries, entries)
    }

    fn append_heard(
        &mut self,
        entries: &[Entry],
        end: Option<StopReason>,
    ) -> Result<Vec<Entry>, Infallible> {
        let said = self.said.take();
        let mut all = entries.to_vec();
        match said.is_empty() {
            true => all.extend(end.map(Entry::End)),
            false => all.push(Entry::Message(Message::user(said.join(", ")))),
        }
        self.append(&all)?;
        Ok(all)
    }
}

impl Executor for Fake {
    type Error = std::io::Error;

    fn execute(
        &mut self,
        call: &RunCall,
        _cancel: &CancellationToken,
    ) -> impl Future<Output = Result<Executed, std::io::Error>> {
        self.seen.push(call.id.0.clone());
        let output = |value: Value, error: Option<ToolError>, concludes: bool| {
            Executed::Finished(RunOutput {
                reference: Some(format!("exec/{}", call.id)),
                value,
                console: vec![format!("ran {}", call.code)],
                error,
                exits: Vec::new(),
                concludes,
            })
        };
        let result = match call.code.as_str() {
            "throw" => Ok(output(
                Value::Null,
                Some(ToolError {
                    name: "Error".into(),
                    message: "boom".into(),
                }),
                false,
            )),
            "suspend" => Ok(Executed::Suspended),
            "conclude" => Ok(output(json!({"report": "done"}), None, true)),
            "conclude after more" => {
                self.said.borrow_mut().push("more");
                Ok(output(json!({"report": "done"}), None, true))
            }
            "crash" => Err(std::io::Error::other("the process died")),
            "abort" => {
                self.abort.as_ref().unwrap().cancel();
                Ok(output(json!("finished anyway"), None, false))
            }
            other => Ok(output(json!(other), None, false)),
        };
        async move { result }
    }
}

fn run_turn(calls: &[(&str, Value)]) -> MockTurn {
    calls.iter().fold(MockTurn::new(), |t, (id, args)| {
        t.tool_call(*id, "run", args.clone())
    })
}

fn at_most(turns: u32) -> TurnLimit {
    TurnLimit {
        turns,
        set_by: "a test".into(),
    }
}

fn agent(mock: &Arc<MockApi>) -> Agent {
    Agent::new(
        Client::new().with(mock.clone()),
        MockApi::model(),
        Config::new("You are a test.", "declare function noop(): void;\n"),
    )
}

/// (call id, is_error, parsed text) of every tool result in the transcript, in order.
fn results(transcript: &[Entry]) -> Vec<(String, bool, Value)> {
    transcript
        .iter()
        .filter_map(|e| match e {
            Entry::Message(Message::ToolResult {
                call_id,
                is_error,
                content,
                ..
            }) => {
                let theseus_ai::UserContent::Text { text } = &content[0] else {
                    panic!("text result")
                };
                Some((
                    call_id.0.clone(),
                    *is_error,
                    serde_json::from_str(text).unwrap(),
                ))
            }
            _ => None,
        })
        .collect()
}

fn kinds(transcript: &[Entry]) -> Vec<&'static str> {
    transcript
        .iter()
        .map(|e| match e {
            Entry::Message(Message::User { .. }) => "user",
            Entry::Message(Message::Assistant(_)) => "assistant",
            Entry::Message(Message::ToolResult { .. }) => "result",
            Entry::Cut(_) => "cut",
            Entry::End(_) => "end",
        })
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn two_calls_the_first_throwing_each_get_one_result_in_order() {
    let mock = MockApi::new([
        run_turn(&[
            ("c1", json!({"code": "throw"})),
            ("c2", json!({"code": "2"})),
        ]),
        MockTurn::new().text("done"),
    ]);
    let mut transcript = Vec::new();
    let mut fake = Fake::default();
    let mut agent = agent(&mock);
    let turns = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = turns.clone();
    agent.subscribe(move |e| match e {
        LoopEvent::TurnStart { turn } => log.borrow_mut().push(format!("start {turn}")),
        LoopEvent::TurnEnd { turn } => log.borrow_mut().push(format!("end {turn}")),
        _ => {}
    });
    let out = agent.run(&mut transcript, &mut fake, "go").await.unwrap();

    assert_eq!(out.exit, Exit::Ended(StopReason::Stop));
    assert_eq!(*turns.borrow(), ["start 1", "end 1", "start 2", "end 2"]);
    assert_eq!(fake.seen, ["c1", "c2"]);
    assert_eq!(
        kinds(&transcript),
        ["user", "assistant", "result", "result", "assistant", "end"]
    );
    let r = results(&transcript);
    assert_eq!(r.len(), 2);
    assert_eq!((r[0].0.as_str(), r[0].1), ("c1", true));
    assert_eq!(r[0].2["error"]["message"], "boom");
    assert_eq!((r[1].0.as_str(), r[1].1), ("c2", false));
    assert_eq!(r[1].2["value"], "2");
    assert_eq!(r[1].2["ref"], "exec/c2");
    // The second request saw both results, right after the assistant message that asked.
    let second = &mock.requests()[1];
    assert_eq!(second.messages.len(), 4);
    assert_eq!(second.tools.len(), 1);
    assert!(second.system.contains("declare function noop"));
}

#[tokio::test(flavor = "current_thread")]
async fn malformed_calls_get_an_error_result_and_never_reach_the_executor() {
    let mock = MockApi::new([
        MockTurn::new()
            .tool_call("a", "run", json!({}))
            .tool_call("b", "run", json!({"code": 7}))
            .tool_call("c", "shell", json!({"code": "ls"}))
            .tool_call_chunks("d", "run", ["{not json"])
            .tool_call("e", "run", json!({"code": "ok"})),
        MockTurn::new().text("fine"),
    ]);
    let mut transcript = Vec::new();
    let mut fake = Fake::default();
    let out = agent(&mock)
        .run(&mut transcript, &mut fake, "go")
        .await
        .unwrap();
    assert_eq!(out.exit, Exit::Ended(StopReason::Stop));
    assert_eq!(fake.seen, ["e"]);
    let r = results(&transcript);
    let flags: Vec<(&str, bool)> = r.iter().map(|(id, e, _)| (id.as_str(), *e)).collect();
    assert_eq!(
        flags,
        [
            ("a", true),
            ("b", true),
            ("c", true),
            ("d", true),
            ("e", false)
        ]
    );
    assert!(
        r.iter()
            .take(4)
            .all(|(_, _, v)| v["error"]["name"] == "InvalidCall")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_concluding_script_ends_the_loop_and_later_calls_still_get_a_result() {
    let mock = MockApi::new([run_turn(&[
        ("c1", json!({"code": "conclude"})),
        ("c2", json!({"code": "never"})),
    ])]);
    let mut transcript = Vec::new();
    let mut fake = Fake::default();
    let out = agent(&mock)
        .run(&mut transcript, &mut fake, "go")
        .await
        .unwrap();
    assert_eq!(
        out.exit,
        Exit::Ended(StopReason::Concluded {
            call: theseus_ai::ToolCallId("c1".into()),
            value: json!({"report": "done"}),
        })
    );
    assert_eq!(fake.seen, ["c1"]);
    assert_eq!(
        kinds(&transcript),
        ["user", "assistant", "result", "result", "end"]
    );
    let r = results(&transcript);
    assert_eq!(r[0].2["concluded"], true);
    assert_eq!(r[1].2["error"]["name"], "NotRun");
    assert_eq!(mock.requests().len(), 1);
}

/// A crash between the model's answer and the results: the second process asks the model only
/// for the turn after, and re-asks the executor for the same call id.
#[tokio::test(flavor = "current_thread")]
async fn resuming_never_asks_the_model_for_a_turn_the_transcript_holds() {
    let first = MockApi::new([run_turn(&[("c1", json!({"code": "crash"}))])]);
    let mut transcript = Vec::new();
    let mut fake = Fake::default();
    let err = agent(&first).run(&mut transcript, &mut fake, "go").await;
    assert!(err.is_err());
    assert_eq!(kinds(&transcript), ["user", "assistant"]);

    // The executor now has a record for c1 (as a ledger-backed one would after the crash).
    let rewrite = |t: &mut Vec<Entry>| {
        let Entry::Message(Message::Assistant(a)) = &mut t[1] else {
            unreachable!()
        };
        let theseus_ai::AssistantContent::ToolCall(call) = &mut a.content[0] else {
            unreachable!()
        };
        call.arguments = json!({"code": "recorded"});
    };
    rewrite(&mut transcript);
    let second = MockApi::new([MockTurn::new().text("all done")]);
    let mut fake = Fake::default();
    let mut agent = agent(&second);
    let starts = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = starts.clone();
    agent.subscribe(move |e| {
        if matches!(e, LoopEvent::MessageStart { .. }) {
            counter.set(counter.get() + 1);
        }
    });
    let out = agent
        .run(&mut transcript, &mut fake, "ignored")
        .await
        .unwrap();
    assert_eq!(out.exit, Exit::Ended(StopReason::Stop));
    assert_eq!(fake.seen, ["c1"]);
    assert_eq!(second.requests().len(), 1);
    assert_eq!(starts.get(), 1);
    assert_eq!(
        kinds(&transcript),
        ["user", "assistant", "result", "assistant", "end"]
    );
    // An ended transcript resumes to its end, asking nobody anything.
    let third = MockApi::new([]);
    let out = agent_run_again(&third, &mut transcript).await;
    assert_eq!(out, Exit::Ended(StopReason::Stop));
    assert!(third.requests().is_empty());
}

async fn agent_run_again(mock: &Arc<MockApi>, transcript: &mut Vec<Entry>) -> Exit {
    let mut fake = Fake::default();
    let out = agent(mock).run(transcript, &mut fake, "x").await.unwrap();
    assert!(fake.seen.is_empty());
    out.exit
}

#[tokio::test(flavor = "current_thread")]
async fn a_suspended_call_leaves_the_turn_open_until_the_loop_runs_again() {
    let mock = MockApi::new([run_turn(&[
        ("c1", json!({"code": "1"})),
        ("c2", json!({"code": "suspend"})),
    ])]);
    let mut transcript = Vec::new();
    let mut fake = Fake::default();
    let out = agent(&mock)
        .run(&mut transcript, &mut fake, "go")
        .await
        .unwrap();
    assert_eq!(
        out.exit,
        Exit::Suspended {
            call: theseus_ai::ToolCallId("c2".into())
        }
    );
    assert_eq!(kinds(&transcript), ["user", "assistant"]);
    assert_eq!(fake.seen, ["c1", "c2"]);
}

#[tokio::test(flavor = "current_thread")]
async fn what_is_said_is_heard_before_the_model_is_asked_and_before_the_loop_ends() {
    let says = |said: &Said| Fake {
        said: said.clone(),
        ..Fake::default()
    };
    let said = Said::default();

    // Before the first request, all at once; and after a final answer, when it came meanwhile.
    let mock = MockApi::new([MockTurn::new().text("hello"), MockTurn::new().text("bye")]);
    let mut told = Told::hears(&said);
    said.borrow_mut().extend(["also this", "and that"]);
    let mut first = agent(&mock);
    let more = said.clone();
    first.subscribe(move |e| {
        if matches!(e, LoopEvent::MessageStart { turn: 1 }) {
            more.borrow_mut().push("more");
        }
    });
    let out = first.run(&mut told, &mut says(&said), "go").await.unwrap();
    assert_eq!(out.exit, Exit::Ended(StopReason::Stop));
    let heard = ["user", "user", "assistant", "user", "assistant", "end"];
    assert_eq!(kinds(&told.entries), heard);
    let asked = mock.requests();
    assert_eq!(asked[0].messages[1], Message::user("also this, and that"));
    assert_eq!(asked[1].messages[3], Message::user("more"));

    // A report waits for what was said while its script ran, and the calls after it stay unrun.
    let mock = MockApi::new([
        run_turn(&[
            ("c1", json!({"code": "conclude after more"})),
            ("c2", json!({"code": "2"})),
        ]),
        run_turn(&[("c3", json!({"code": "conclude"}))]),
    ]);
    let (mut told, mut fake) = (Told::hears(&said), says(&said));
    let out = agent(&mock).run(&mut told, &mut fake, "go").await.unwrap();
    assert!(matches!(&out.exit,
        Exit::Ended(StopReason::Concluded { call, .. }) if call.0 == "c3"));
    let heard = [
        "user",
        "assistant",
        "result",
        "result",
        "user",
        "assistant",
        "result",
        "end",
    ];
    assert_eq!(kinds(&told.entries), heard);
    assert_eq!(fake.seen, ["c1", "c3"]);

    // With no turn left to act on it, the report counts and the message stays where it was.
    let mock = MockApi::new([run_turn(&[("c1", json!({"code": "conclude after more"}))])]);
    let mut config = Config::new("You are a test.", "");
    config.turn_limit = Some(at_most(1));
    let mut last = Agent::new(Client::new().with(mock), MockApi::model(), config);
    let mut told = Told::hears(&said);
    let out = last.run(&mut told, &mut says(&said), "go").await.unwrap();
    assert!(matches!(
        out.exit,
        Exit::Ended(StopReason::Concluded { .. })
    ));
    assert_eq!(*said.borrow(), ["more"]);
}

#[tokio::test(flavor = "current_thread")]
async fn after_an_abort_no_call_starts_and_every_call_still_gets_a_result() {
    let mock = MockApi::new([run_turn(&[
        ("c1", json!({"code": "abort"})),
        ("c2", json!({"code": "2"})),
    ])]);
    let mut agent = agent(&mock);
    let mut fake = Fake {
        abort: Some(agent.cancel_token()),
        ..Fake::default()
    };
    let mut transcript = Vec::new();
    let out = agent.run(&mut transcript, &mut fake, "go").await.unwrap();
    assert_eq!(out.exit, Exit::Ended(StopReason::Aborted));
    assert_eq!(fake.seen, ["c1"]);
    let r = results(&transcript);
    assert_eq!(r[0].2["value"], "finished anyway");
    assert_eq!(r[1].2["error"]["name"], "Aborted");
    assert_eq!(kinds(&transcript).last(), Some(&"end"));
}

/// The provider sends the whole answer after the abort; the loop takes none of it, and keeps the
/// words apart from what was answered.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_that_streams_in_full_after_an_abort_is_not_taken() {
    for (turn, kept) in [
        (run_turn(&[("c1", json!({"code": "1"}))]), None),
        (MockTurn::new().text("done"), Some("done")),
    ] {
        let mock = MockApi::new([turn]);
        let mut agent = agent(&mock);
        let cancel = agent.cancel_token();
        agent.subscribe(move |e| {
            if matches!(e, LoopEvent::MessageUpdate { .. }) {
                cancel.cancel();
            }
        });
        let mut transcript = Vec::new();
        let mut fake = Fake::default();
        let out = agent.run(&mut transcript, &mut fake, "go").await.unwrap();
        assert_eq!(out.exit, Exit::Ended(StopReason::Aborted));
        let cut = transcript.iter().find_map(|e| match e {
            Entry::Cut(said) => Some(said.as_str()),
            _ => None,
        });
        assert_eq!(cut, kept);
        let mut left = kinds(&transcript);
        left.retain(|k| *k != "cut");
        assert_eq!(left, ["user", "end"]);
        assert_eq!(transcript.last(), Some(&Entry::End(StopReason::Aborted)));
        assert!(fake.seen.is_empty());
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_limit_on_turns_ends_the_loop_and_says_who_set_it() {
    let mock = MockApi::new([
        run_turn(&[("c1", json!({"code": "1"}))]),
        run_turn(&[("c2", json!({"code": "2"}))]),
    ]);
    let mut agent = Agent::new(
        Client::new().with(mock.clone()),
        MockApi::model(),
        Config {
            turn_limit: Some(at_most(1)),
            ..Config::new("s", "")
        },
    );
    let mut transcript = Vec::new();
    let out = agent
        .run(&mut transcript, &mut Fake::default(), "go")
        .await
        .unwrap();
    assert_eq!(
        out.exit,
        Exit::Ended(StopReason::Budget {
            turns: 1,
            spend: None,
            set_by: Some("a test".into()),
        })
    );
    assert_eq!(mock.requests().len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_provider_error_ends_the_loop_and_the_failed_turn_is_not_recorded() {
    let mock =
        MockApi::new([MockTurn::new()
            .text("partial")
            .end(MockEnd::Fail(AiError::Provider {
                message: "overloaded".into(),
            }))]);
    let mut transcript = Vec::new();
    let out = agent(&mock)
        .run(&mut transcript, &mut Fake::default(), "go")
        .await
        .unwrap();
    assert!(matches!(
        out.exit,
        Exit::Ended(StopReason::Error {
            error: AiError::Provider { .. }
        })
    ));
    assert_eq!(kinds(&transcript), ["user", "cut", "end"]);
    assert_eq!(transcript[1], Entry::Cut("partial".into()));
}

#[tokio::test]
async fn what_was_said_before_goes_ahead_of_the_transcript_and_costs_no_turns() {
    let mock = MockApi::new([MockTurn::new().text("Two.")]);
    let mut config = Config::new("You are a test.", "");
    config.history = vec![Message::user("one?"), Message::user("two?")];
    config.turn_limit = Some(at_most(1));
    let client = Client::new().with(mock.clone());
    let mut agent = Agent::new(client, MockApi::model(), config);
    let mut transcript = Vec::new();
    let out = agent
        .run(&mut transcript, &mut Fake::default(), "three?")
        .await
        .unwrap();
    assert_eq!(out.exit, Exit::Ended(StopReason::Stop));
    let asked = &mock.requests()[0].messages;
    let words = ["one?", "two?", "three?"].map(Message::user);
    assert_eq!(asked.as_slice(), words);
    assert_eq!(transcript.len(), 3, "only this run's: prompt, answer, end");
}

#[tokio::test]
async fn a_token_handed_out_before_aborts_the_loop() {
    let mock = MockApi::new([MockTurn::new().text("late")]);
    let mut agent = agent(&mock);
    let token = CancellationToken::new();
    agent.cancel_with(token.clone());
    token.cancel();
    let out = agent
        .run(&mut Vec::new(), &mut Fake::default(), "hi")
        .await
        .unwrap();
    assert_eq!(out.exit, Exit::Ended(StopReason::Aborted));
}

#[test]
fn a_run_no_loop_drives_is_ended_with_a_result_for_every_call() {
    let user = Entry::Message(Message::user("go"));
    let mut requesting = vec![user.clone()];
    assert_eq!(
        theseus_loop::abort(&mut requesting).unwrap(),
        StopReason::Aborted
    );
    assert_eq!(kinds(&requesting), ["user", "end"]);
    // ended once: nothing is added to it
    assert_eq!(
        theseus_loop::abort(&mut requesting).unwrap(),
        StopReason::Aborted
    );
    assert_eq!(requesting.len(), 2);
}

#[tokio::test(flavor = "current_thread")]
async fn a_suspended_call_gets_its_result_when_the_run_is_ended_from_outside() {
    let mock = MockApi::new([run_turn(&[
        ("c1", json!({"code": "suspend"})),
        ("c2", json!({"code": "2"})),
    ])]);
    let mut transcript = Vec::new();
    agent(&mock)
        .run(&mut transcript, &mut Fake::default(), "go")
        .await
        .unwrap();
    assert_eq!(kinds(&transcript), ["user", "assistant"]);
    theseus_loop::abort(&mut transcript).unwrap();
    assert_eq!(
        kinds(&transcript),
        ["user", "assistant", "result", "result", "end"]
    );
    let results = results(&transcript);
    assert_eq!((results[0].0.as_str(), results[1].0.as_str()), ("c1", "c2"));
    assert!(
        results
            .iter()
            .all(|(_, e, v)| *e && v["error"]["name"] == "Aborted")
    );
}
