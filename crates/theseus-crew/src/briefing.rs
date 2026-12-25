//! The first message a crew gets, and all it hears of the talk its work comes from
//! (`spec/Briefing.tla`). It is written from the ledger and the World each time, so a run after a
//! crash, on another model, or of a new try is told the same.
//!
//! One function writes each part, and [`briefing`] keeps their order: what was agreed about this
//! work comes first, then what holds for all of the project's work, then where the work stands.
//! What was agreed is never cut: `thread.propose` refuses a brief longer than
//! [`theseus_host::MAX_BRIEF`]. The other parts each have a limit of their own.

use std::fmt::Write as _;

use theseus_genesis::{Decisions, Rules, decided, for_goal};
use theseus_host::canon::{Bundle, Concept, Status, Way};
use theseus_host::ledger::{Ledger, Task, Verdict};

use crate::sail::{report_of, unreported};
use crate::{Failure, fail};

/// Longest line about the project, in characters.
const PROJECT_LINE: usize = 400;
/// Most principles told; the World has the others.
const PRINCIPLES: usize = 8;
/// What the reports of earlier work may take up together, in characters.
const EARLIER: usize = 6_000;

/// The whole of it, in its order. A part with nothing to say is left out.
pub fn briefing(ledger: &Ledger, task: &Task, world: Option<&Bundle>) -> Result<String, Failure> {
    let decisions = Decisions::read(ledger.reading()).map_err(fail)?;
    let parts = [
        work(task),
        agreed(ledger, task)?,
        world.map_or_else(String::new, |w| rules(&Rules::of(&decisions, w))),
        world.map_or_else(String::new, |w| project(&decisions, w)),
        world.map_or_else(String::new, |w| goals(&decisions, task, w)),
        thread(task, world),
        earlier(ledger, task)?,
        CLOSING.to_owned(),
    ];
    let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    Ok(parts.join("\n"))
}

const CLOSING: &str = "\
Do the work with run, and keep to every line above that holds for it. If one cannot be kept, say so \
in your report. Read more with thread.task() and canon.*, and end with report.";

fn work(task: &Task) -> String {
    format!("Your Task is {} \"{}\".\n", task.id, task.title)
}

/// Briefing.tla `AgreedIsTold` and `PlanIsTold`: whole, and whose words are whose.
fn agreed(ledger: &Ledger, task: &Task) -> Result<String, Failure> {
    let agreed = ledger.agreed(task.id).map_err(fail)?;
    let said = agreed.brief.said.iter().map(|q| format!("\"{}\"", q.words));
    let sent = ledger.dispatches(task.id).map_err(fail)?;
    let gate = sent.iter().rev().find_map(|d| d.gate);
    let verdicts = match gate {
        Some(gate) => ledger.verdicts_with_words(gate).map_err(fail)?,
        None => Vec::new(),
    };
    // one message often asks for several things, and each crew hears the whole of it
    let part = match agreed.brief.said.is_empty() {
        true => String::new(),
        false => format!(
            "Your part of that: \"{}\". Leave anything else they asked for to others. How they want it done holds for you too.\n",
            task.title
        ),
    };
    let approved = verdicts.into_iter().filter(|v| v.1 == Verdict::Approved);
    Ok([
        list("The person said, in these words:", said),
        part,
        list("Theseus added, on the card they saw:", agreed.brief.added),
        list("The crew that planned this part added:", agreed.planned),
        list(
            "The person approved this work, and said:",
            approved.map(|(_, _, words)| format!("\"{words}\"")),
        ),
    ]
    .concat())
}

/// The rules the person picked, whole, the one picked last first. Whether one with a condition holds
/// for this work is for its crew to see. A rule that only a page says is none (Canon.tla `HeldTo`).
fn rules(rules: &Rules) -> String {
    let ways = rules.held.iter().map(|h| &h.way);
    let (all, some): (Vec<&Way>, Vec<&Way>) = ways.partition(|w| w.for_all_work());
    let all = list(
        "The person holds all work to:",
        all.iter().map(|w| w.line()),
    );
    let some = some
        .iter()
        .map(|w| format!("when {}: {}", w.when, w.line()));
    let some = list("And to these, where the work is of that kind:", some);
    let order = match rules.held.is_empty() {
        true => "",
        false => {
            "What the person said for this work goes before a rule, and a newer rule, which stands higher, before an older one.\n"
        }
    };
    [&all, &some, order].concat()
}

/// What the person decided about the project, and apart from it what its pages say that is not on
/// record as theirs: anybody may have written that. What nobody has decided yet is left out.
fn project(decisions: &Decisions, world: &Bundle) -> String {
    let theirs = |c: &Concept| decisions.stands_in(c);
    [
        list(
            "The person decided about the project:",
            about(world, theirs),
        ),
        list(
            "The project's pages also say this. The person has not decided it with Theseus, so tell nobody that they did:",
            about(world, |c| !theirs(c)),
        ),
    ]
    .concat()
}

/// What the pages that `counts` say of the project.
fn about(world: &Bundle, counts: impl Fn(&Concept) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    if world.read("world.md").is_some_and(&counts) {
        let decided = decided(world);
        lines.extend(decided.vision.map(|v| format!("What it is for: {v}")));
        lines.extend(decided.who.map(|w| format!("Who it is for: {w}")));
    }
    let holds = |c: &&Concept| c.is_type("Principle") && c.status != Some(Status::Deprecated);
    let principles = world.concepts().filter(holds).filter(|c| counts(c));
    let principles: Vec<_> = principles.collect();
    lines.extend(principles.iter().take(PRINCIPLES).map(|c| {
        let title = c.title.as_deref().unwrap_or(c.id.as_str());
        let about = c.description.as_deref().unwrap_or_default();
        format!("Principle: {title}. {about}").trim_end().to_owned()
    }));
    if let Some(more) = principles.len().checked_sub(PRINCIPLES).filter(|n| *n > 0) {
        lines.push(format!(
            "{more} more principles: canon.search(\"\", {{ kind: \"Principle\" }})"
        ));
    }
    lines.iter().map(|l| cut(l, PROJECT_LINE)).collect()
}

/// What the person said that holds for the goals this work serves, and for no other work, and apart
/// from it what the pages of those goals say that is not on record as theirs.
fn goals(decisions: &Decisions, task: &Task, world: &Bundle) -> String {
    let up = world.why(&task.serves);
    let above = up.iter().flat_map(|w| w.hops.iter().map(|h| h.to.as_str()));
    let up: Vec<_> = [task.serves.as_str()].into_iter().chain(above).collect();
    let lines = |theirs: bool| {
        let pages = up.iter().filter(move |id| {
            let page = world.read(id);
            page.is_some_and(|c| decisions.stands_in(c) == theirs)
        });
        let lines = pages.flat_map(|id| for_goal(world, id));
        lines.map(|l| cut(&l, PROJECT_LINE)).collect::<Vec<_>>()
    };
    [
        list("The person said about the goal this serves:", lines(true)),
        list(
            "The page of the goal also says this. The person has not decided it with Theseus, so tell nobody that they did:",
            lines(false),
        ),
    ]
    .concat()
}

/// What the Task serves, up to the Vision.
fn thread(task: &Task, world: Option<&Bundle>) -> String {
    let serves = &task.serves;
    let Some(world) = world else {
        return format!("It serves {serves} (the World is not loaded).\n");
    };
    let title = world.read(serves).and_then(|c| c.title.as_deref());
    let mut out = format!("It serves {serves} \"{}\".\n", title.unwrap_or_default());
    if let Some(why) = world.why(serves) {
        let _ = writeln!(out, "The thread to the Vision: {why}");
    }
    out
}

/// The work it is part of, the try before it, and what the Tasks it waited for reported.
fn earlier(ledger: &Ledger, task: &Task) -> Result<String, Failure> {
    let mut out = String::new();
    let tried = ledger.tries(task.id).map_err(fail)?;
    let reports = task.after.len() + usize::from(tried.is_some());
    let each = EARLIER / reports.max(1);
    if let Some(parent) = task.parent {
        let p = ledger.task(parent).map_err(fail)?;
        let _ = writeln!(out, "It is part of {parent} \"{}\".", p.title);
    }
    if let Some(of) = tried {
        let last = ledger.runs_of(of).map_err(fail)?.pop();
        out.push_str(&match last.as_ref().and_then(report_of) {
            Some((status, summary)) => {
                let summary = cut(&summary, each);
                format!("It tries again what {of} reported {status}: {summary:?}\n")
            }
            None => {
                let ended = last.map_or_else(|| "without a run".into(), |r| unreported(ledger, &r));
                format!("It tries again {of}, which ended {}\n", cut(&ended, each))
            }
        });
    }
    for &dep in &task.after {
        let d = ledger.task(dep).map_err(fail)?;
        let last = ledger.runs_of(dep).map_err(fail)?.pop();
        out.push_str(&match last.as_ref().and_then(report_of) {
            Some((status, summary)) => format!(
                "It follows {dep} \"{}\", which reported {status}: {:?}\n",
                d.title,
                cut(&summary, each)
            ),
            None => format!("It follows {dep} \"{}\", which is {}.\n", d.title, d.status),
        });
    }
    Ok(out)
}

/// `lines` under `head`; nothing without a line.
fn list(head: &str, lines: impl IntoIterator<Item = String>) -> String {
    let lines: String = lines.into_iter().map(|l| format!("- {l}\n")).collect();
    match lines.is_empty() {
        true => lines,
        false => format!("{head}\n{lines}"),
    }
}

/// At most `max` characters of `text`, and a word that says so if there was more.
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        None => text.to_owned(),
        Some((at, _)) => format!("{} … (cut here)", text[..at].trim_end()),
    }
}
