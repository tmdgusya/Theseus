//! The loop's meter: every model request is reported with what it used, and a spend budget that
//! has run out ends the loop at the next request step, before the model is asked.

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;

use serde_json::{Value, json};
use theseus_ai::{
    AiError, CancellationToken, Client, MockApi, MockEnd, MockTurn, Pricing, StopReason as AiStop,
    Usage,
};
use theseus_loop::{
    Agent, Config, Entry, Executed, Executor, Exit, Meter, MeterError, RunCall, RunOutput, Spent,
    StopReason,
};

/// Every `run` call returns its code.
struct Echo;

impl Executor for Echo {
    type Error = std::io::Error;

    fn execute(
        &mut self,
        call: &RunCall,
        _cancel: &CancellationToken,
    ) -> impl Future<Output = Result<Executed, std::io::Error>> {
        let output = RunOutput {
            reference: None,
            value: json!(call.code),
            console: Vec::new(),
            error: None,
            exits: Vec::new(),
            concludes: false,
        };
        async move { Ok(Executed::Finished(output)) }
    }
}

/// What the meter was told, request by request.
#[derive(Debug, PartialEq)]
struct Seen {
    turn: u32,
    input: u64,
    output: u64,
    failed: bool,
    priced: bool,
}

/// A token budget: exhausted once `limit` tokens are spent.
struct Tokens {
    limit: u64,
    seen: Rc<RefCell<Vec<Seen>>>,
}

impl Meter for Tokens {
    fn exhausted(&mut self) -> Result<Option<Value>, MeterError> {
        let spent: u64 = self.seen.borrow().iter().map(|s| s.input + s.output).sum();
        Ok((spent >= self.limit).then(|| json!({ "limit": self.limit, "spent": spent })))
    }

    fn spent(&mut self, s: &Spent<'_>) -> Result<(), MeterError> {
        self.seen.borrow_mut().push(Seen {
            turn: s.turn,
            input: s.message.usage.input,
            output: s.message.usage.output,
            failed: matches!(s.message.stop_reason, AiStop::Failed(_)),
            priced: s.priced,
        });
        Ok(())
    }
}

fn used(input: u64, output: u64) -> Usage {
    Usage {
        input,
        output,
        ..Usage::default()
    }
}

fn call(turn: u32, input: u64, output: u64) -> MockTurn {
    MockTurn::new()
        .tool_call(
            format!("c{turn}"),
            "run",
            json!({ "code": turn.to_string() }),
        )
        .usage(used(input, output))
}

fn agent(turns: Vec<MockTurn>, limit: u64, seen: &Rc<RefCell<Vec<Seen>>>) -> (Agent, Arc<MockApi>) {
    let mock = MockApi::new(turns);
    let mut model = MockApi::model();
    model.pricing = Pricing {
        input: 3.0,
        output: 15.0,
        ..Pricing::default()
    };
    let mut agent = Agent::new(
        Client::new().with(mock.clone()),
        model,
        Config::new("You are metered.", ""),
    );
    agent.meter(Tokens {
        limit,
        seen: seen.clone(),
    });
    (agent, mock)
}

#[tokio::test(flavor = "current_thread")]
async fn every_request_is_metered_answered_or_failed() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (mut agent, _) = agent(
        vec![
            call(1, 100, 10),
            call(2, 200, 20),
            MockTurn::new()
                .text("partial")
                .usage(used(5, 1))
                .end(MockEnd::Fail(AiError::Provider {
                    message: "overloaded".into(),
                })),
        ],
        u64::MAX,
        &seen,
    );
    let mut transcript = Vec::new();
    let out = agent.run(&mut transcript, &mut Echo, "go").await.unwrap();
    assert!(matches!(out.exit, Exit::Ended(StopReason::Error { .. })));
    let seen = seen.take();
    let expect = |turn, input, output, failed| Seen {
        turn,
        input,
        output,
        failed,
        priced: true,
    };
    assert_eq!(
        seen,
        [
            expect(1, 100, 10, false),
            expect(2, 200, 20, false),
            expect(3, 5, 1, true),
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_spent_budget_ends_the_loop_before_the_model_is_asked_again() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (mut agent, mock) = agent(
        vec![
            call(1, 90, 10),
            call(2, 90, 10),
            call(3, 90, 10),
            call(4, 90, 10),
        ],
        250,
        &seen,
    );
    let mut transcript = Vec::new();
    let out = agent.run(&mut transcript, &mut Echo, "go").await.unwrap();
    let end = StopReason::Budget {
        turns: 3,
        spend: Some(json!({ "limit": 250, "spent": 300 })),
        set_by: None,
    };
    assert_eq!(out.exit, Exit::Ended(end.clone()));
    // Three requests went out; the fourth turn never did.
    assert_eq!(mock.requests().len(), 3);
    assert_eq!(seen.borrow().len(), 3);
    assert_eq!(transcript.last(), Some(&Entry::End(end)));

    // Resumed, the loop has ended: no request, nothing spent.
    let out = agent.run(&mut transcript, &mut Echo, "go").await.unwrap();
    assert!(matches!(out.exit, Exit::Ended(StopReason::Budget { .. })));
    assert_eq!(mock.requests().len(), 3);
}

#[tokio::test(flavor = "current_thread")]
async fn an_unpriced_model_is_metered_in_tokens_alone() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mock = MockApi::new([MockTurn::new().text("hi").usage(used(4, 2))]);
    let mut agent = Agent::new(
        Client::new().with(mock),
        MockApi::model(),
        Config::new("s", ""),
    );
    agent.meter(Tokens {
        limit: u64::MAX,
        seen: seen.clone(),
    });
    agent.run(&mut Vec::new(), &mut Echo, "go").await.unwrap();
    assert_eq!(
        seen.take(),
        [Seen {
            turn: 1,
            input: 4,
            output: 2,
            failed: false,
            priced: false
        }]
    );
}
