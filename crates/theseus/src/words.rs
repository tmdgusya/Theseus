//! What the bridge says back, for someone who talks with Theseus and has not read its docs: the
//! work by its title, the user as "you", no record ids, in every language of the bridge. The ledger
//! and the CLI keep their own words.

use std::fmt;
use std::process::ExitCode;

use theseus_crew::Tally;
use theseus_host::ledger::{self, DispatchDecision, Ledger, TaskId};
use theseus_lang::{Lang, Phrase};
use theseus_loop::{Exit, StopReason};

use crate::{budget, exit_code};

/// What went wrong, for whoever reads it on the bridge: without the name of the part that says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrong {
    pub why: Phrase,
    /// It is that the ledger's file did not take a word, or give one.
    pub of_file: bool,
}

/// How something went on a thread of its own.
pub type Came = Result<Phrase, Wrong>;

impl Wrong {
    /// The same, with `say` told of it.
    pub fn with<T: Into<String>>(self, say: impl Fn(Lang, &str) -> T) -> Wrong {
        Wrong {
            why: Phrase::with(|lang| say(lang, self.why.is(lang))),
            of_file: self.of_file,
        }
    }
}

/// Of an error that says itself what is wrong, and is not about the ledger's file.
macro_rules! told {
    ($($error:ty: |$e:ident| $why:expr),+ $(,)?) => {$(
        impl From<$error> for Wrong {
            fn from($e: $error) -> Wrong {
                Wrong { why: $why, of_file: false }
            }
        }
    )+};
}

told! {
    Phrase: |e| e,
    String: |e| e.into(),
    &str: |e| e.into(),
    std::io::Error: |e| e.into(),
    theseus_host::canon::Error: |e| e.into(),
    theseus_host::canon::InvalidId: |e| e.to_string().into(),
    theseus_genesis::Error: |e| e.said(),
    theseus_genesis::Full: |e| Phrase::with(|lang| e.said(lang)),
    theseus_fantasy::Error: |e| e.to_string().into(),
}

impl From<ledger::Error> for Wrong {
    fn from(e: ledger::Error) -> Wrong {
        Wrong {
            why: Phrase::with(|lang| e.said(lang)),
            of_file: e.is_of_file(),
        }
    }
}

impl From<theseus_dream::DreamError> for Wrong {
    fn from(e: theseus_dream::DreamError) -> Wrong {
        match e {
            theseus_dream::DreamError::Ledger(e) => e.into(),
            e => Phrase::with(|lang| e.said(lang)).into(),
        }
    }
}

impl From<theseus_improve::Error> for Wrong {
    fn from(e: theseus_improve::Error) -> Wrong {
        match e {
            theseus_improve::Error::Ledger(e) => e.into(),
            e => e.to_string().into(),
        }
    }
}

impl From<theseus_crew::Failure> for Wrong {
    fn from(e: theseus_crew::Failure) -> Wrong {
        Wrong {
            why: e.why,
            of_file: e.of_file,
        }
    }
}

/// In English, for the command line.
impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.why.en())
    }
}

impl std::error::Error for Wrong {}

impl From<Wrong> for Phrase {
    fn from(e: Wrong) -> Phrase {
        e.why
    }
}

/// A Task by its title; a conversation by the name the bridge has for it.
pub fn named(ledger: &Ledger, task: TaskId) -> Phrase {
    if ledger.is_conversation(task).unwrap_or(false) {
        return Phrase::of(|l| l.talk.yours);
    }
    ledger
        .task(task)
        .map_or_else(|_| task.to_string(), |t| quoted(&t.title))
        .into()
}

pub fn quoted(title: &str) -> String {
    format!("“{title}”")
}

/// How a Task's last run ended, in a line: an error when `theseus run` would exit failing. A run
/// that waits for an answer says nothing: its question is on the screen.
pub fn ended(ledger: &Ledger, task: TaskId, exit: &Exit) -> Came {
    let work = named(ledger, task);
    let say = |say: &dyn Fn(Lang, &str) -> String| Phrase::with(|lang| say(lang, work.is(lang)));
    let said = match exit {
        Exit::Suspended { call } => match crate::print::waiting(ledger, task, call) {
            Some(_) => Phrase::default(),
            None => say(&|lang, work| lang.came.waits(&work)),
        },
        Exit::Ended(StopReason::Concluded { value, .. }) => {
            let report = &value["report"];
            let how = |lang: Lang, work: &str| {
                let t = &lang.came;
                match report["status"].as_str() {
                    Some("done") => t.done(&work),
                    Some("partial") => t.partly(&work),
                    Some("blocked") => t.stuck(&work),
                    Some("failed") => t.not_worked_out(&work),
                    _ => t.ended(&work),
                }
            };
            match report["summary"].as_str().filter(|s| !s.is_empty()) {
                Some(summary) => say(&|lang, work| {
                    format!("{}: {}", how(lang, work), theseus_tui::flat(summary))
                }),
                None => say(&|lang, work| format!("{}.", how(lang, work))),
            }
        }
        Exit::Ended(StopReason::Stop) => {
            let last = ledger.runs_of(task).ok().and_then(|mut runs| runs.pop());
            let how = last.map_or_else(
                || Phrase::of(|l| l.came.no_report),
                |run| theseus_crew::unreported(ledger, &run),
            );
            say(&|lang, work| lang.came.ended_how(&work, &how.is(lang)))
        }
        Exit::Ended(StopReason::Budget {
            turns,
            spend,
            set_by,
        }) => {
            let why = budget::stopped(u64::from(*turns), spend.as_ref(), set_by.as_ref());
            let then = go_on(ledger, task);
            say(&|lang, work| {
                let (why, then) = (why.is(lang), then.is(lang));
                lang.came.stopped_goes_on(&work, &why, &then)
            })
        }
        Exit::Ended(StopReason::Error { error }) => {
            say(&|lang, work| lang.came.stopped(&work, &error.said(lang)))
        }
        // stopping it was the user's own doing, so it is no failure
        Exit::Ended(StopReason::Aborted) if ledger.is_stopped(task).unwrap_or(false) => {
            return Ok(say(&|lang, work| lang.came.is_stopped(&work)));
        }
        Exit::Ended(StopReason::Aborted) => say(&|lang, work| lang.came.was_stopped(&work)),
    };
    if exit_code(exit) == ExitCode::SUCCESS {
        Ok(said)
    } else {
        Err(said.into())
    }
}

/// How work that a limit ended goes on.
fn go_on(ledger: &Ledger, task: TaskId) -> Phrase {
    let offered = (ledger.task(task).ok())
        .and_then(|t| t.parent)
        .is_some_and(|p| ledger.is_conversation(p).unwrap_or(false));
    match offered {
        true => Phrase::of(|l| l.ended.stays_and_goes_on(&task)),
        false => Phrase::of(|l| l.ended.stays),
    }
}

/// What one dispatch did. What it asks shows as questions of their own.
pub fn dispatched(ledger: &Ledger, tally: &Tally) -> Came {
    let mut lines: Vec<Phrase> = Vec::new();
    let mut line = |task: TaskId, say: &dyn Fn(Lang, &str) -> String| {
        let work = named(ledger, task);
        lines.push(Phrase::with(|lang| say(lang, work.is(lang))));
    };
    for (task, decision) in &tally.decided {
        match decision {
            DispatchDecision::Held => match last_reason(ledger, *task) {
                Some(why) => line(*task, &|lang, work| {
                    let why = why.is(lang).trim_end_matches('.');
                    lang.came.cannot_start(&work, &why)
                }),
                None => line(*task, &|lang, work| lang.came.cannot(&work)),
            },
            DispatchDecision::Declined => line(*task, &|lang, work| lang.came.as_you_said(&work)),
            DispatchDecision::Asked => line(*task, &|lang, work| lang.came.go_ahead(&work)),
            // how it went is told below; a crew that asks shows its question
            DispatchDecision::Dispatched => {}
        }
    }
    for (task, why) in &tally.ashore {
        line(*task, &|lang, work| {
            lang.came.waits_to_start(&work, &why.is(lang))
        });
    }
    for (task, why) in &tally.stuck {
        lines.push(stuck(&named(ledger, *task), why));
    }
    let mut failed = false;
    for (task, exit) in &tally.sailed {
        match ended(ledger, *task, exit) {
            Ok(said) if said.is_empty() => {}
            Ok(said) => lines.push(said),
            Err(said) => {
                failed = true;
                lines.push(said.why);
            }
        }
    }
    for (task, failure) in &tally.failures {
        failed = true;
        let work = named(ledger, *task);
        lines.push(Phrase::with(|lang| {
            lang.helm
                .work_no_go_on(&work.is(lang), &failure.why.is(lang))
        }));
    }
    if tally.decided.is_empty() && lines.is_empty() && tally.sailed.is_empty() {
        lines.push(Phrase::of(|l| l.came.none_ready));
    }
    let said = joined(&lines, "\n");
    if failed { Err(said.into()) } else { Ok(said) }
}

/// `all` in one, `between` them.
pub fn joined(all: &[Phrase], between: &str) -> Phrase {
    Phrase::with(|lang| {
        let all: Vec<&str> = all.iter().map(|p| p.is(lang)).collect();
        all.join(between)
    })
}

/// Work that was cut off and that no model can go on with.
pub fn stuck(work: &Phrase, why: &Phrase) -> Phrase {
    Phrase::with(|lang| lang.came.cut_off(&work.is(lang), &why.is(lang)))
}

fn last_reason(ledger: &Ledger, task: TaskId) -> Option<Phrase> {
    let all = ledger.dispatches(task).ok()?;
    Some(all.last()?.reason.clone())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::literals::{literals, sources};

    /// Our own words. Whoever talks with Theseus never has to learn them.
    const INNER: [&str; 15] = [
        "voyage",
        "voyages",
        "epoch",
        "epochs",
        "l0",
        "l1",
        "l2",
        "dispatcher",
        "sovereign",
        "sovereign's",
        "vision",
        "canon",
        "ledger",
        "inscribe",
        "inscription",
    ];

    /// What never reaches a card or a notice, by its file and a piece of it.
    const ELSEWHERE: &[(&str, &str)] = &[
        // scripts the engine runs, and what they fail with
        ("theseus/src/proposals.rs", "The sovereign set this goal."),
        ("theseus/src/proposals.rs", "The sovereign said this goal "),
        ("theseus/src/proposals.rs", "The sovereign dropped this "),
        (
            "theseus/src/proposals.rs",
            "The sovereign took up this goal",
        ),
        (
            "theseus/src/proposals.rs",
            "// The sovereign holds work to this from now on",
        ),
        ("theseus-tui/src/lib.rs", "// The sovereign set this goal."),
        ("theseus-tui/src/lib.rs", "// The sovereign said this goal "),
        ("theseus-tui/src/lib.rs", "// The sovereign dropped this "),
        (
            "theseus-tui/src/lib.rs",
            "// The sovereign took up this goal",
        ),
        (
            "theseus-tui/src/lib.rs",
            "// The sovereign holds work to this from now on",
        ),
        (
            "theseus-tui/src/lib.rs",
            "// The page of a rule reads again as the sovereign",
        ),
        // the logbook's record, which the bridge tells in its own words (record.rs)
        ("theseus/src/proposals.rs", "The sovereign rejected {what}"),
        ("theseus/src/proposals.rs", "The goal the sovereign "),
        ("theseus/src/proposals.rs", " is in the World: commit "),
        ("theseus-tui/src/record.rs", "The sovereign approved "),
        ("theseus-tui/src/record.rs", "The sovereign rejected "),
        ("theseus-tui/src/record.rs", "The sovereign "),
        ("theseus-tui/src/record.rs", "The goal the sovereign "),
        (
            "theseus-tui/src/record.rs",
            " reads again as the sovereign decided it",
        ),
        // `theseus why proposal/N`, on the command line
        (
            "theseus/src/proposals.rs",
            "in the World since {at}, commit ",
        ),
        ("theseus/src/proposals.rs", "the sovereign"),
        // the one file that is opened with a command of that name
        ("theseus-lang/src/en.rs", "this file belongs to the ledger"),
        // two pages of the World, by the names it gives them
        (
            "theseus-lang/src/en.rs",
            "Philosophy and Vision change only",
        ),
    ];

    /// Texts of the bridge that tell a record in its own words: `/why`, and the steps of a crew.
    const RECORDS: [&str; 7] = ["why", "story", "sent", "lineage", "log", "reason", "night"];

    /// `table` without the groups in [`RECORDS`].
    fn without_records(table: &str) -> String {
        let mut left = table.to_owned();
        for group in RECORDS {
            let at = left.find(&format!("\n    {group}: "));
            let at = at.unwrap_or_else(|| panic!("there is no group {group}"));
            let end = at + left[at..].find("\n    },\n").expect("a group ends");
            left.replace_range(at..end, "");
        }
        left
    }

    /// The first inner word of a sentence, or that it shows a commit's hash. Commands keep their
    /// names, and a single word is a key or a label, not a sentence.
    fn inner(said: &str) -> Option<String> {
        // a line that goes on in the next one of the source
        let said: String = said.split("\\\n").map(str::trim_start).collect();
        let said = said
            .replace("/improve hull sovereign", "")
            .replace("\\n", " ");
        if said.contains("commit {") {
            return Some("a commit's hash".into());
        }
        let bare = |w: &str| {
            let end = |c: char| !c.is_alphanumeric();
            w.trim_matches(end).to_lowercase()
        };
        let words: Vec<String> = said.split_whitespace().map(bare).collect();
        if words.iter().filter(|w| !w.is_empty()).count() < 2 {
            return None;
        }
        words.into_iter().find(|w| INNER.contains(&w.as_str()))
    }

    #[test]
    fn no_card_or_notice_speaks_our_inner_words() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        sources(&crates.join("theseus-tui/src"), &mut files);
        sources(&crates.join("theseus/src/helm"), &mut files);
        for one in [
            "helm",
            "acts",
            "autonomy",
            "budget",
            "proposals",
            "words",
            "resume",
            "ship",
        ] {
            files.push(crates.join(format!("theseus/src/{one}.rs")));
        }
        files.push(crates.join("theseus-genesis/src/place.rs"));
        let texts = crates.join("theseus-lang/src/en.rs");
        files.push(texts.clone());
        files.retain(|f| f.exists() && !f.components().any(|c| c.as_os_str() == "tests"));
        // the ship of the random walk is compiled for tests only
        files.retain(|f| {
            f.parent()
                .is_none_or(|d| !d.ends_with("theseus-tui/src/walk"))
        });
        // the why pages tell the record in its own words
        files.retain(|f| !f.ends_with("theseus-tui/src/why.rs"));
        files.retain(|f| !f.ends_with("theseus-tui/src/story.rs"));
        let (mut found, mut used) = (Vec::new(), vec![false; ELSEWHERE.len()]);
        let mut read = 0;
        for file in &files {
            let mut source = std::fs::read_to_string(file).unwrap();
            if *file == texts {
                source = without_records(&source);
            }
            for said in literals(&source) {
                read += 1;
                let sql = ["SELECT ", "FROM ", "INSERT "];
                if sql.iter().any(|k| said.contains(k)) {
                    continue;
                }
                let Some(word) = inner(said) else {
                    continue;
                };
                let known = ELSEWHERE
                    .iter()
                    .position(|(f, piece)| file.ends_with(f) && said.contains(piece));
                match known {
                    Some(i) => used[i] = true,
                    None => found.push(format!("{word}: “{said}” in {}", file.display())),
                }
            }
        }
        assert!(read > 2000, "only {read} literals were read");
        assert!(
            found.is_empty(),
            "a card or a notice says these. Say it in the words of whoever reads it: {found:#?}"
        );
        for (i, (file, piece)) in ELSEWHERE.iter().enumerate() {
            assert!(used[i], "“{piece}” is not in {file} any more");
        }
    }

    #[test]
    fn inner_words_are_found_in_sentences_only() {
        assert_eq!(inner("task/3 is in no Voyage; at L2 it").unwrap(), "voyage");
        assert_eq!(inner("at L2, the crew").unwrap(), "l2");
        assert!(inner("it is in the World, commit {commit}").is_some());
        assert_eq!(inner(r"no epoch\nyet").unwrap(), "epoch");
        for fine in [
            "sovereign",
            "/improve hull sovereign makes them wait",
            "you undo it",
        ] {
            assert_eq!(inner(fine), None, "{fine}");
        }
    }
}
