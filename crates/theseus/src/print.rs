//! What the binary prints for people: a run's turns, the dispatcher's decisions and crews, the
//! crew table. The event stream (`--events`, `--json`) carries everything; this is the readable cut.

use std::fmt::Write as _;
use std::path::Path;

use theseus_ai::{Message, ToolCallId};
use theseus_crew::{Crew, CrewEvent, Role, Tally};
use theseus_host::ledger::{DispatchDecision, Ledger, Petition, SpendOf, Talk, TaskId, plain};
use theseus_host::{declarations, host_api_hash};
use theseus_loop::{Exit, LoopEvent, StopReason};

/// Prints as `println!` does, for people: what a model or a page wrote cannot move the cursor,
/// write over a line or turn one around ([`plain`]). Everything the command line says goes
/// through here, or through [`show`], and what it says on stderr through [`complain!`].
macro_rules! say {
    ($($said:tt)*) => { println!("{}", theseus_host::ledger::plain(&format!($($said)*))) };
}
macro_rules! complain {
    ($($said:tt)*) => { eprintln!("{}", theseus_host::ledger::plain(&format!($($said)*))) };
}
pub(crate) use {complain, say};

/// [`say!`] for text that has its lines already.
pub fn show(text: &str) {
    print!("{}", plain(text));
}

/// Words of somebody else inside a line of ours: they cannot begin a line of their own.
pub fn inline(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Words of somebody else that may take several lines, each of them under `margin` but the first.
pub fn under(words: &str, margin: &str) -> String {
    let words = words.trim_end().replace("\r\n", "\n").replace('\r', "\n");
    words.replace('\n', &format!("\n{margin}"))
}

fn indent(text: &str, prefix: &str) -> String {
    text.lines()
        .map(|l| format!("{prefix}{l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A model spec for people: a mock file by its name alone.
pub fn short_model(spec: &str) -> String {
    match spec.strip_prefix("mock:") {
        Some(file) => format!(
            "mock:{}",
            Path::new(file)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(file)
        ),
        None => spec.to_owned(),
    }
}

pub fn loop_event(event: &LoopEvent) {
    match event {
        LoopEvent::AgentStart { resumed: true } => say!("… resuming"),
        LoopEvent::TurnStart { turn } => say!("── turn {turn}"),
        LoopEvent::MessageEnd {
            message: Message::Assistant(a),
        } => {
            let text = a.text();
            if !text.trim().is_empty() {
                say!("{}", indent(text.trim(), "  "));
            }
        }
        LoopEvent::ToolExecutionStart { call, code } => {
            say!("▶ run {call}");
            if let Some(code) = code {
                say!("{}", indent(code.trim(), "  │ "));
            }
        }
        LoopEvent::MessageEnd {
            message: Message::ToolResult {
                content, is_error, ..
            },
        } => {
            for c in content {
                if let theseus_ai::UserContent::Text { text } = c {
                    let mark = if *is_error { "✗" } else { "◀" };
                    let shown: String = text.chars().take(600).collect();
                    let more = if text.chars().count() > 600 {
                        " …"
                    } else {
                        ""
                    };
                    say!("{mark} {shown}{more}");
                }
            }
        }
        _ => {}
    }
}

/// How a crew's last run ended, in a line.
pub fn ending(exit: &Exit) -> String {
    match exit {
        Exit::Ended(StopReason::Concluded { call, value }) => {
            let report = &value["report"];
            format!(
                "{call} reported {} — {}",
                report["status"].as_str().unwrap_or("?"),
                report["summary"].as_str().unwrap_or("")
            )
        }
        Exit::Ended(StopReason::Stop) => "the model stopped without a report".into(),
        Exit::Ended(StopReason::Budget { turns, spend }) => {
            crate::budget::stopped(u64::from(*turns), spend.as_ref())
        }
        Exit::Ended(StopReason::Error { error }) => error.to_string(),
        Exit::Ended(StopReason::Aborted) => "stopped".into(),
        Exit::Suspended { call } => format!("{call} waits for the sovereign"),
    }
}

pub fn crew_event(event: &CrewEvent) {
    match event {
        CrewEvent::TaskDecided {
            task,
            title,
            role,
            rule,
            autonomy,
            decision,
            reason,
            petition,
            ..
        } => {
            let mark = match decision {
                DispatchDecision::Dispatched => "◆",
                DispatchDecision::Asked => "?",
                DispatchDecision::Declined | DispatchDecision::Held => "✗",
            };
            say!("{mark} {task} {title:?} → {role} ({rule}) · {decision} at {autonomy}: {reason}");
            if let Some(petition) = petition {
                say!(
                    "  answer with: theseus answer {} approve, then: theseus dispatch",
                    petition.0
                );
            }
        }
        CrewEvent::CrewStart { task, role, crews } => {
            say!("▶ {task} · the {role} sets out ({crews} at sea)");
        }
        CrewEvent::RunStart {
            task,
            run,
            role,
            model,
            retry_of,
        } => {
            let retry =
                retry_of.map_or_else(String::new, |r| format!(", retrying {r} on the next model"));
            say!("  {run} · {task} · {role} on {}{retry}", short_model(model));
        }
        CrewEvent::CrewEnd {
            task,
            role,
            exit,
            crews,
        } => {
            say!(
                "■ {task} · the {role} is back: {} ({crews} at sea)",
                ending(exit)
            );
        }
        CrewEvent::Stop { task } => say!("✕ {task} is stopped by the sovereign"),
        CrewEvent::TaskSettled { task, status } => say!("↑ {task} is now {status}"),
        CrewEvent::VoyageClosed { voyage } => {
            say!("⚑ the Voyage {voyage} closed: every Task in it is finished")
        }
    }
}

/// The open petition that `call` of the Task's last run waits on.
pub fn waiting(ledger: &Ledger, task: TaskId, call: &ToolCallId) -> Option<Petition> {
    let run = ledger.runs_of(task).ok()?.pop()?;
    let execution = ledger.call_execution(run.id, &call.0).ok().flatten();
    let open = ledger.open_petitions().unwrap_or_default();
    open.into_iter().find(|p| Some(p.execution) == execution)
}

/// Theseus's answer to a message, and the Tasks it offered in it.
pub fn reply(
    ledger: &Ledger,
    message: &Talk,
    exit: &Exit,
) -> Result<String, theseus_crew::Failure> {
    let mut out = theseus_crew::talk::answer(ledger, message)?;
    if !out.is_empty() {
        out.push('\n');
    }
    if !matches!(
        exit,
        Exit::Ended(StopReason::Stop | StopReason::Concluded { .. })
    ) {
        let what = if out.is_empty() {
            "no answer"
        } else {
            "not finished"
        };
        out.push_str(&format!("✗ {what}: {}\n", ending(exit)));
    }
    for task in ledger
        .offers(message.id)
        .map_err(|e| theseus_crew::Failure(e.to_string()))?
    {
        let agreed = ledger
            .agreed(task.id)
            .map_err(|e| theseus_crew::Failure(e.to_string()))?;
        out.push_str(&format!("\n◇ {} {:?}\n", task.id, task.title));
        for q in &agreed.brief.said {
            out.push_str(&format!("  you said: “{}”\n", q.words));
        }
        for line in &agreed.brief.added {
            out.push_str(&format!("  I add: {line}\n"));
        }
        out.push_str(&format!("  start it with: theseus start {}\n", task.id));
    }
    let cards = ledger
        .act_offers(message.conversation)
        .map_err(|e| theseus_crew::Failure(e.to_string()))?;
    for card in cards.iter().filter(|c| c.message == message.id) {
        for o in &card.options {
            out.push_str(&format!("\n◇ {}\n", o.says));
            if !o.note.is_empty() {
                out.push_str(&format!("  {}\n", o.note));
            }
            let how = if card.look { "open it" } else { "choose it" };
            out.push_str(&format!(
                "  {how} on the bridge: run theseus, or type {} there\n",
                o.line
            ));
        }
    }
    Ok(out)
}

/// The end of `theseus run` or of one run resumed: how the Task's last run ended.
pub fn run_exit(ledger: &Ledger, task: TaskId, exit: &Exit) {
    let Some(run) = ledger.runs_of(task).ok().and_then(|mut r| r.pop()) else {
        return;
    };
    let run = run.id;
    match exit {
        Exit::Suspended { call } => match waiting(ledger, task, call) {
            Some(p) => say!(
                "⚑ {run} waits for the sovereign: {} asks {:?}\n  answer with: theseus answer {} \"<answer>\", then: theseus resume",
                p.id,
                p.question,
                p.id.0
            ),
            None => say!("▒ {run} waits on {call}"),
        },
        Exit::Ended(StopReason::Stop) => {
            say!("■ {run} ended: the model stopped without a report")
        }
        Exit::Ended(_) => say!("■ {run} ended: {}", ending(exit)),
    }
    if let Ok(spent) = ledger.spend(SpendOf::Run(run))
        && spent.requests > 0
    {
        say!("  spent {}", crate::budget::spend(&spent));
    }
}

pub fn tally(ledger: &Ledger, tally: &Tally) {
    for line in tally_lines(ledger, tally) {
        say!("{line}");
    }
}

/// What one dispatch did, and what waits for the sovereign after it.
pub fn tally_lines(ledger: &Ledger, tally: &Tally) -> Vec<String> {
    let count = |d: DispatchDecision| tally.decided.iter().filter(|(_, x)| *x == d).count();
    if tally.decided.is_empty()
        && tally.sailed.is_empty()
        && tally.ashore.is_empty()
        && tally.stuck.is_empty()
    {
        return vec![
            "nothing to dispatch: no proposed Task is ready, and no dispatched one has work left"
                .into(),
        ];
    }
    let mut lines = vec![format!(
        "dispatch: {} dispatched, {} asked, {} held, {} declined; {} crews came back",
        count(DispatchDecision::Dispatched),
        count(DispatchDecision::Asked),
        count(DispatchDecision::Held),
        count(DispatchDecision::Declined),
        tally.sailed.len()
    )];
    for (task, why) in &tally.ashore {
        lines.push(format!("{task} stays in port: {why}"));
    }
    for (task, why) in &tally.stuck {
        lines.push(format!("{task} cannot go on yet: {why}"));
    }
    let waiting: Vec<String> = ledger
        .open_petitions()
        .unwrap_or_default()
        .iter()
        .map(|p| p.id.to_string())
        .collect();
    if !waiting.is_empty() {
        lines.push(format!(
            "waiting for the sovereign: {} (see: theseus petitions)",
            waiting.join(", ")
        ));
    }
    lines
}

/// `theseus crew <role>`: the role, then the declarations its runs get, word for word. The
/// `host-api` hash is the plank every run of the role carries.
pub fn crew_role(role: &Role) -> String {
    let mut out = String::new();
    role_block(&mut out, role);
    let _ = writeln!(out, "  role-spec {}", role.digest());
    let _ = writeln!(out, "  host-api  {}\n", host_api_hash(&role.grant));
    out.push_str(&declarations(&role.grant));
    out
}

/// `/crew <role>`: the role as [`crew`] lists it.
pub fn crew_member(role: &Role) -> String {
    let mut out = String::new();
    role_block(&mut out, role);
    out
}

/// `/crew`: each role in three lines.
pub fn crew_brief(crew: &Crew) -> String {
    let mut out = String::new();
    for role in crew.roles() {
        let _ = writeln!(out, "{} · {}", role.name, role.summary);
        let models: Vec<String> = role.chain().iter().map(|m| short_model(m)).collect();
        let _ = writeln!(out, "  may {}", may(role));
        let _ = writeln!(out, "  on {}\n", models.join(", or else "));
    }
    out.push_str("/crew scout shows one of them in full.");
    out
}

/// What a role is allowed to do, in words. The exact calls are its grant.
fn may(role: &Role) -> String {
    let has = |any: &[&str]| any.iter().any(|f| role.grant.functions().contains(f));
    let all = [
        (["fs.read", "fs.list"], "read files"),
        (["fs.write", "fs.edit"], "change files"),
        (["sh", "sh"], "run commands"),
        (
            ["canon.propose", "canon.propose"],
            "suggest what to remember",
        ),
        (["thread.propose", "thread.propose"], "offer more work"),
        (["petition.ask", "petition.ask"], "ask you"),
    ];
    let can: Vec<&str> = all
        .iter()
        .filter(|(f, _)| has(f))
        .map(|(_, what)| *what)
        .collect();
    match can.is_empty() {
        true => "read what Theseus knows, and nothing else".into(),
        false => can.join(", "),
    }
}

fn role_block(out: &mut String, role: &Role) {
    let _ = writeln!(out, "{} · {}", role.name, role.title);
    if !role.summary.is_empty() {
        let _ = writeln!(out, "  {}", role.summary);
    }
    let models: Vec<String> = role.chain().iter().map(|m| short_model(m)).collect();
    let _ = writeln!(out, "  may       {}", may(role));
    let _ = writeln!(out, "  models    {}", models.join(" → "));
    let _ = writeln!(out, "  grant     {}", role.grant.functions().join(" "));
    let _ = writeln!(out, "  budget    {} turns", role.turns);
    if !role.keywords.is_empty() {
        let _ = writeln!(out, "  keywords  {}", role.keywords.join(", "));
    }
    if role.independent {
        let _ = writeln!(
            out,
            "  reviews   independently: never on a provider of the work it reviews"
        );
    }
    let _ = writeln!(out, "  defined   {}", role.source.join(", then "));
}

/// `theseus crew`: each role, what it may call, the models it tries, where it is defined.
pub fn crew(crew: &Crew) -> String {
    let mut out = String::new();
    for role in crew.roles() {
        role_block(&mut out, role);
        out.push('\n');
    }
    for problem in crew.problems() {
        let _ = writeln!(out, "✗ left out: {problem}");
    }
    let _ = writeln!(
        out,
        "A Task names its role in thread.propose({{ role }}); otherwise a keyword of its title picks one, else {}.",
        theseus_crew::DEFAULT_ROLE
    );
    out
}
