//! What the binary prints for people: a run's turns, the dispatcher's decisions and crews, the
//! crew table. The event stream (`--events`, `--json`) carries everything; this is the readable cut.

use std::fmt::Write as _;
use std::path::Path;

use theseus_ai::{Message, ToolCallId};
use theseus_crew::{Crew, CrewEvent, Role, Tally};
use theseus_host::ledger::{
    Brief, DispatchDecision, Ledger, Petition, SpendOf, Talk, TaskId, plain,
};
use theseus_host::{declarations, host_api_hash};
use theseus_lang::{Lang, padded};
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
        Exit::Ended(StopReason::Budget {
            turns,
            spend,
            set_by,
        }) => crate::budget::stopped(u64::from(*turns), spend.as_ref(), set_by.as_ref())
            .en()
            .to_owned(),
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
        .map_err(|e| theseus_crew::Failure::new(e.to_string()))?
    {
        let agreed = ledger
            .agreed(task.id)
            .map_err(|e| theseus_crew::Failure::new(e.to_string()))?;
        out.push_str(&format!("\n◇ {} {:?}\n", task.id, task.title));
        out.push_str(&brief(&agreed.brief));
        out.push_str(&format!("  start it with: theseus start {}\n", task.id));
    }
    let cards = ledger
        .act_offers(message.conversation)
        .map_err(|e| theseus_crew::Failure::new(e.to_string()))?;
    for card in cards.iter().filter(|c| c.message == message.id) {
        for o in &card.options {
            out.push_str(&format!("\n◇ {}\n", o.says.en()));
            out.push_str(
                &o.tells
                    .as_ref()
                    .map_or_else(String::new, |t| brief(&t.brief)),
            );
            for line in o.note.en().lines() {
                out.push_str(&format!("  {line}\n"));
            }
            if o.keeps.is_some() || o.tells.is_some() {
                out.push_str("  pick it on the bridge: run theseus\n");
                continue;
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

/// What a card shows of a talk, and whose words are whose.
fn brief(brief: &Brief) -> String {
    let said = brief.said.iter().map(|q| {
        let by = if q.pasted { " (pasted)" } else { "" };
        format!("  you said{by}: “{}”\n", q.words)
    });
    let added = brief.added.iter().map(|line| format!("  I add: {line}\n"));
    said.chain(added).collect()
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
        lines.push(format!("{task} stays in port: {}", why.en()));
    }
    for (task, why) in &tally.stuck {
        lines.push(format!("{task} cannot go on yet: {}", why.en()));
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
    role_block(&mut out, role, Lang::En);
    let _ = writeln!(out, "  role-spec {}", role.digest());
    let _ = writeln!(out, "  host-api  {}\n", host_api_hash(&role.grant, true));
    out.push_str(&declarations(&role.grant, true));
    out
}

/// `/crew <role>`: the role as [`crew`] lists it.
pub fn crew_member(role: &Role, lang: Lang) -> String {
    let mut out = String::new();
    role_block(&mut out, role, lang);
    out
}

/// `/crew`: each role in three lines.
pub fn crew_brief(crew: &Crew, lang: Lang) -> String {
    let t = &lang.role;
    let mut out = String::new();
    for role in crew.roles() {
        let _ = writeln!(out, "{} · {}", role.name, role.does(lang));
        let models: Vec<String> = role.chain().iter().map(|m| short_model(m)).collect();
        let _ = writeln!(out, "  {}", t.may(&role.may_said(lang)));
        let _ = writeln!(out, "  {}\n", t.on(&models.join(t.or_else)));
    }
    out.push_str(t.one_in_full);
    out
}

fn role_block(out: &mut String, role: &Role, lang: Lang) {
    let t = &lang.role;
    let field = |out: &mut String, name: &str, value: &str| {
        let _ = writeln!(out, "  {}{value}", padded(name, 10));
    };
    let _ = writeln!(out, "{} · {}", role.name, role.title);
    if !role.summary.is_empty() {
        let _ = writeln!(out, "  {}", role.does(lang));
    }
    let models: Vec<String> = role.chain().iter().map(|m| short_model(m)).collect();
    field(out, t.l_may, &role.may_said(lang));
    field(out, t.l_models, &models.join(" → "));
    field(out, t.l_grant, &role.grant.functions().join(" "));
    let turns = role.turns.map(|n| t.at_most(&n));
    field(out, t.l_turns, turns.as_deref().unwrap_or(t.no_limit));
    if !role.keywords.is_empty() {
        field(out, t.l_keywords, &role.keywords.join(", "));
    }
    if role.independent {
        field(out, t.l_reviews, t.alone);
    }
    field(out, t.l_defined, &role.source.join(t.then));
}

/// `theseus crew`: each role, what it may call, the models it tries, where it is defined.
pub fn crew(crew: &Crew) -> String {
    let mut out = String::new();
    for role in crew.roles() {
        role_block(&mut out, role, Lang::En);
        out.push('\n');
    }
    for problem in crew.problems() {
        let _ = writeln!(out, "✗ left out: {}: {}", problem.0, problem.1.en());
    }
    let _ = writeln!(
        out,
        "A Task names its role in thread.propose({{ role }}). Without one, work offered in a conversation goes to {0}; for any other a keyword of its title picks one, else {0}.",
        theseus_crew::DEFAULT_ROLE
    );
    out
}
