//! `theseus why`: from a record back up Ariadne's thread. An execution leads to its planks (and
//! for a rigging plank the night applied, its lineage back to the waking runs behind it), its
//! journal, the run (and the attempts before it) and the crew role it ran as, the Task it served
//! with the dispatcher's decision about it, the Task that proposed it (and so on up), the Tasks
//! proposed under it, and the Canon path from the Task's Goal to the Vision. Where the thread
//! breaks, the output says so; it never fills a gap.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;
use theseus_crew::Failure;
use theseus_host::bridge::OFFER;
use theseus_host::canon::{ALL_WORK, Canon, History, Status, ThreadEnd};
use theseus_host::ledger::{
    ActOffer, Brief, ExecutionId, JournalState, Ledger, ModeChangeId, Ref, Run, SpendOf, Task,
    TaskId, WordId, held,
};
use theseus_lang::{Lang, Phrase};

use crate::budget;
use crate::print::short_model;
use crate::proposals;
use theseus_genesis::Ship;

pub fn why(ledger: &Ledger, db: &Path, world: &Path, target: Ref) -> Result<String, Failure> {
    let mut w = Why::new(ledger, db, world);
    w.reference(target, 0)?;
    Ok(w.out)
}

/// The reason behind `task/N`: what was agreed about it, what it was held to, and its purpose; with
/// its runs and their executions, to go on from.
pub fn task(ledger: &Ledger, db: &Path, world: &Path, id: TaskId) -> Result<String, Failure> {
    let gone = |_| Failure::new(format!("{id} does not exist in this ledger"));
    let task = ledger.task(id).map_err(gone)?;
    let mut w = Why::new(ledger, db, world);
    let runs = ledger.runs_of(id).map_err(err)?;
    let read = runs.last().and_then(|r| r.world.as_ref());
    let world = read.map_or_else(|| world.to_path_buf(), PathBuf::from);
    w.task(&task, 0, &world)?;
    for run in &runs {
        let calls = ledger.calls_of(run.id).map_err(err)?;
        let calls: Vec<_> = calls.iter().map(ToString::to_string).collect();
        let calls = match calls.is_empty() {
            true => "nothing ran".to_owned(),
            false => calls.join(", "),
        };
        w.field(
            0,
            "run",
            format!("{} · {} · {} · {calls}", run.id, ended(run), run.role),
        );
    }
    w.shield(0, SpendOf::Task(id))?;
    w.spend(0, SpendOf::Task(id), &id.to_string())?;
    Ok(w.out)
}

struct Why<'a> {
    ledger: &'a Ledger,
    /// The ledger's file, where the night's records are too.
    db: PathBuf,
    /// The World to read when a record names none (an execution outside a run).
    world: PathBuf,
    canons: BTreeMap<PathBuf, Result<Canon, String>>,
    /// Executions, runs and entries already printed, so a shared ancestor appears once.
    seen: BTreeSet<String>,
    out: String,
}

fn err(e: impl std::fmt::Display) -> Failure {
    Failure::new(e.to_string())
}

impl Why<'_> {
    fn new<'a>(ledger: &'a Ledger, db: &Path, world: &Path) -> Why<'a> {
        Why {
            ledger,
            db: db.to_path_buf(),
            world: world.to_path_buf(),
            canons: BTreeMap::new(),
            seen: BTreeSet::new(),
            out: String::new(),
        }
    }

    fn line(&mut self, depth: usize, text: impl AsRef<str>) {
        let pad = "  ".repeat(depth);
        for (i, l) in text.as_ref().lines().enumerate() {
            let lead = if i == 0 { "" } else { "         " };
            let _ = writeln!(self.out, "{pad}{lead}{l}");
        }
    }

    fn field(&mut self, depth: usize, name: &str, value: impl AsRef<str>) {
        self.line(depth + 1, format!("{name:<9}{}", value.as_ref()));
    }

    fn reference(&mut self, r: Ref, depth: usize) -> Result<(), Failure> {
        if self.ledger.origin_of(&r).map_err(err)?.is_none() {
            return Err(Failure::new(format!("{r} does not exist in this ledger")));
        }
        match r {
            Ref::Exec(id) => self.execution(id, None, depth),
            Ref::Call(id, seq) => self.execution(id, Some(seq), depth),
            Ref::Petition(id) => {
                let p = self.ledger.petition(id).map_err(err)?;
                let answer = match (&p.answer, &p.answered_at) {
                    (Some(a), Some(at)) => format!("answered {a:?} at {at}"),
                    _ => "not answered yet".into(),
                };
                self.line(depth, format!("{id} · {:?} · {answer}", p.question));
                self.field(depth, "asked by", format!("{}#{}", p.execution, p.seq));
                self.line(depth, format!("◀ {}#{}", p.execution, p.seq));
                self.execution(p.execution, Some(p.seq), depth + 1)
            }
            Ref::Log(id) => self.log(id, depth),
            Ref::Word(id) => self.word(id, depth),
            Ref::Task(id) => {
                let task = self.ledger.task(id).map_err(err)?;
                self.task(&task, depth, &self.world.clone())
            }
            Ref::Proposal(id) => {
                let p = self.ledger.proposal(id).map_err(err)?;
                self.line(depth, proposals::headline(&p));
                for (name, value) in proposals::facts(&p) {
                    self.field(depth, name, value);
                }
                let canon = Canon::open(&self.world).ok();
                if let Some(but) = canon.and_then(|c| proposals::altered(self.ledger, &c, id)) {
                    self.field(depth, "but", but.en());
                }
                if depth == 0 {
                    let diff = proposals::diff(&p).map_err(Failure::new)?;
                    self.field(depth, "diff", format!("\n{diff}"));
                }
                self.line(depth, format!("◀ proposed by {}#{}", p.execution, p.seq));
                self.execution(p.execution, Some(p.seq), depth + 1)
            }
        }
    }

    /// What a card showed of a talk: whose words are whose, and the messages that they are from.
    fn brief(&mut self, depth: usize, brief: &Brief) {
        for q in &brief.said {
            let by = if q.pasted { " (pasted)" } else { "" };
            let said = format!("“{}”{by} · {}", q.words, q.message);
            self.field(depth, "you said", said);
        }
        for line in &brief.added {
            self.field(depth, "added", line);
        }
    }

    /// Something the sovereign said to a crew at work: who heard it, and what came of it.
    fn word(&mut self, id: WordId, depth: usize) -> Result<(), Failure> {
        let told = self.ledger.told_word(id).map_err(err)?;
        let told = told.ok_or_else(|| Failure::new(format!("{id} does not exist")))?;
        match &told.word.sent {
            Some(sent) => {
                let head = format!("{id} · you sent it from a talk at {}", told.word.at);
                self.line(depth, head);
                self.brief(depth, &sent.brief);
            }
            None => {
                self.line(depth, format!("{id} · you said it at {}", told.word.at));
                self.field(depth, "words", format!("“{}”", told.word.text));
            }
        }
        for h in &told.heard {
            let how = match h.briefed {
                true => "in its briefing".to_owned(),
                false => format!("before its step {}", h.step),
            };
            let of = match h.task == told.word.task {
                true => String::new(),
                false => format!(", for {}", h.task),
            };
            self.field(
                depth,
                "heard",
                format!("by {} {how}, at {}{of}", h.run, h.at),
            );
        }
        if told.heard.is_empty() {
            self.field(depth, "heard", "by no crew");
        }
        let answer = self.ledger.answer_to(id).map_err(err)?;
        if let Some(said) = answer.said {
            self.field(depth, "it said", format!("“{}”", short(&said)));
        }
        if !answer.did.is_empty() {
            let did: Vec<_> = answer.did.iter().map(ToString::to_string).collect();
            self.field(depth, "it ran", did.join(" · "));
        }
        if let Some(message) = told.passed {
            self.field(
                depth,
                "answered",
                format!("by Theseus, as {message}: no crew had"),
            );
        }
        if let Some(sent) = &told.word.sent {
            let card = self.ledger.act_offer(sent.card).map_err(err)?;
            let (id, seq) = (card.execution, card.seq);
            self.line(
                depth,
                format!("◀ picked on {}: offered by {id}#{seq}", card.id),
            );
            self.execution(id, Some(seq), depth + 1)?;
        }
        self.line(depth, format!("◀ said to {}", told.word.task));
        let task = self.ledger.task(told.word.task).map_err(err)?;
        self.task(&task, depth + 1, &self.world.clone())
    }

    fn log(&mut self, id: theseus_host::ledger::EntryId, depth: usize) -> Result<(), Failure> {
        if !self.seen.insert(id.to_string()) {
            self.line(depth, format!("{id} (above)"));
            return Ok(());
        }
        let e = self
            .ledger
            .log_entry(id)
            .map_err(err)?
            .ok_or_else(|| Failure::new(format!("{id} does not exist")))?;
        let dream = if e.dream { " · ☾ dream" } else { "" };
        self.line(
            depth,
            format!(
                "{id} · {} · {} watch · {} · signed {}{dream}",
                e.at, e.watch, e.kind, e.signer
            ),
        );
        self.field(depth, "text", format!("{:?}", e.text));
        if let Some(template) = &e.template {
            self.field(
                depth,
                "template",
                format!("{template:?} (placeholders filled by the engine from the cited records)"),
            );
        }
        if let Some(of) = e.corrects {
            self.field(depth, "corrects", of.to_string());
        }
        let cites: Vec<String> = e.cites.iter().map(ToString::to_string).collect();
        self.field(depth, "cites", cites.join(", "));
        match e.call {
            Some((exec, seq)) => {
                self.field(depth, "written", format!("by {exec}#{seq}"));
                self.line(depth, format!("◀ written by {exec}#{seq}"));
                self.execution(exec, Some(seq), depth + 1)?;
            }
            None => self.field(
                depth,
                "written",
                "by the engine when the sovereign answered; no script wrote it",
            ),
        }
        for r in e.cites {
            if matches!(r, Ref::Exec(x) | Ref::Call(x, _) if Some(x) == e.call.map(|c| c.0)) {
                continue;
            }
            self.line(depth, format!("◀ cites {r}"));
            self.reference(r, depth + 1)?;
        }
        Ok(())
    }

    /// A card this call put in the conversation: what it offered, what the sovereign decided and
    /// what came of it.
    fn card(&mut self, card: &ActOffer, depth: usize) -> Result<(), Failure> {
        let words: Vec<String> = card
            .options
            .iter()
            .map(|o| match &o.tells {
                Some(t) => format!("“{}” ({})", o.button.en(), t.task),
                None => format!("“{}” ({})", o.button.en(), o.line),
            })
            .collect();
        self.field(
            depth,
            "card",
            format!("{} · {}", card.id, words.join(" or ")),
        );
        for tells in card.options.iter().filter_map(|o| o.tells.as_ref()) {
            self.brief(depth, &tells.brief);
        }
        let decided = match (&card.choice, card.chosen()) {
            _ if card.look => "nothing to decide: it only shows something".to_owned(),
            (None, _) => "not decided".into(),
            (Some(c), None) => format!("you said not now at {}", c.at),
            (Some(c), Some(o)) if o.tells.is_some() => {
                format!("you chose “{}” at {}", o.button.en(), c.at)
            }
            (Some(c), Some(o)) => {
                format!("you chose “{}” ({}) at {}", o.button.en(), o.line, c.at)
            }
        };
        self.field(depth, "decided", decided);
        if card.chosen().is_some() {
            let came = match card.choice.as_ref().and_then(|c| c.came.as_ref()) {
                Some(Ok(said)) if said.is_empty() => "done".to_owned(),
                Some(Ok(said)) => said.en().to_owned(),
                Some(Err(why)) => format!("refused or failed: {}", why.en()),
                None if held(&self.db, &card.id).is_some() => "under way".into(),
                None => {
                    "not known: the process ended before it was told; it is not done again".into()
                }
            };
            self.field(depth, "result", came);
            if let Some(word) = self.ledger.word_from(card.id).map_err(err)? {
                self.field(depth, "sent", format!("{word}"));
            }
        }
        Ok(())
    }

    fn execution(
        &mut self,
        id: ExecutionId,
        seq: Option<u32>,
        depth: usize,
    ) -> Result<(), Failure> {
        if let Some(seq) = seq {
            match self.ledger.journal_entry(id, seq).map_err(err)? {
                Some(j) => self.line(
                    depth,
                    format!("{id}#{seq} · {} · {} · {}", j.key.name, j.grade, j.state),
                ),
                None => self.line(depth, format!("{id}#{seq} · not in the journal")),
            }
            if let Some(card) = self.ledger.act_offer_at(id, seq).map_err(err)? {
                self.card(&card, depth)?;
            }
        }
        if !self.seen.insert(id.to_string()) {
            self.line(depth, format!("{id} (above)"));
            return Ok(());
        }
        let e = self.ledger.execution(id).map_err(err)?;
        let signer = match &e.model {
            Some(m) => format!("{} ({m})", e.role),
            None => e.role.clone(),
        };
        let until = e
            .ended_at
            .as_deref()
            .map_or_else(|| "…".into(), |at| at.to_owned());
        self.line(
            depth,
            format!(
                "{id} · {} · {} · {signer} · {} → {until}",
                e.status, e.origin, e.started_at
            ),
        );
        self.field(
            depth,
            "code",
            format!(
                "{} lines, sha256 {}",
                e.code.lines().count(),
                &e.code_hash[..12]
            ),
        );
        let planks: Vec<String> = e
            .plank_set
            .0
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        self.field(depth, "planks", planks.join(" "));
        // Rigging planks (`procedure/…`, `prompt/…`): what the night applied, back to why.
        if e.plank_set.0.keys().any(|k| k.contains('/')) {
            let lineage = theseus_night::planks(&self.db, id).map_err(err)?;
            self.field(depth, "rigging", lineage.trim_end());
        }
        let journal = self.ledger.journal(id).map_err(err)?;
        if seq.is_none() {
            for j in journal.iter().filter(|j| j.key.name == OFFER) {
                if let Some(card) = self.ledger.act_offer_at(id, j.seq).map_err(err)? {
                    self.card(&card, depth)?;
                }
            }
        }
        let calls: Vec<String> = journal
            .iter()
            .map(|j| {
                let open = if j.state == JournalState::Intent {
                    " (intent only)"
                } else {
                    ""
                };
                format!("#{} {} {}{open}", j.seq, j.key.name, j.grade)
            })
            .collect();
        let shown = calls
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ");
        let more = calls.len().saturating_sub(12);
        let more = if more > 0 {
            format!(" · … {more} more")
        } else {
            String::new()
        };
        self.field(
            depth,
            "journal",
            format!("{} calls: {shown}{more}", calls.len()),
        );
        self.shield(depth, SpendOf::Execution(id))?;
        if let Some(outcome) = &e.outcome {
            let text = if let Some(r) = outcome.pointer("/completion/report") {
                format!(
                    "report {} — {:?}",
                    r["status"].as_str().unwrap_or("?"),
                    r["summary"].as_str().unwrap_or("")
                )
            } else if let Some(v) = outcome.pointer("/completion/return") {
                format!("returned {}", short(&v.to_string()))
            } else if let Some(error) = outcome.get("error") {
                format!(
                    "failed: {}: {}",
                    error["name"].as_str().unwrap_or("?"),
                    error["message"].as_str().unwrap_or("")
                )
            } else {
                short(&outcome.to_string())
            };
            self.field(depth, "outcome", text);
        }
        self.spend(depth, SpendOf::Execution(id), &id.to_string())?;
        let Some((run_id, call)) = self.ledger.call_of(id).map_err(err)? else {
            if let Some(d) = self.ledger.dispatch_by_gate(id).map_err(err)? {
                self.field(
                    depth,
                    "run",
                    format!(
                        "none: {id} is the dispatcher's gate for {} at {}",
                        d.task, d.autonomy
                    ),
                );
                let task = self.ledger.task(d.task).map_err(err)?;
                return self.task(&task, depth, &self.world.clone());
            }
            self.field(
                depth,
                "run",
                format!("none: {id} was started outside a run (by `theseus exec`, the bridge or a dream), so it serves no Task. The thread stops here."),
            );
            return Ok(());
        };
        if !self.seen.insert(run_id.to_string()) {
            self.field(
                depth,
                "run",
                format!("{run_id} (above) · answered tool call {call}"),
            );
            return Ok(());
        }
        let run = self.ledger.run(run_id).map_err(err)?;
        self.field(
            depth,
            "run",
            format!(
                "{run_id} · {} · answered tool call {call} · model {}",
                ended(&run),
                short_model(&run.model)
            ),
        );
        if let Some(m) = self.ledger.message_of(run_id).map_err(err)? {
            self.field(
                depth,
                "answers",
                format!("{} \"{}\"", m.id, m.text.unwrap_or_default()),
            );
        }
        for send in self.ledger.image_sends(run_id).map_err(err)? {
            let picture = self.ledger.attachment(send.attachment).map_err(err)?;
            let picture = crate::pictures::named(&picture);
            match send.left_out {
                None => self.field(depth, "shown", picture),
                Some(why) => self.field(depth, "not shown", format!("{picture}: {}", why.en())),
            }
        }
        self.shield(depth, SpendOf::Run(run_id))?;
        self.spend(depth, SpendOf::Run(run_id), &run_id.to_string())?;
        let spec = run
            .plank_set
            .0
            .get("role-spec")
            .map_or_else(String::new, |s| format!(" · role-spec {s}"));
        self.field(depth, "role", format!("{}{spec}", run.role));
        self.attempts(&run, depth)?;
        self.spend(depth, SpendOf::Task(run.task), &run.task.to_string())?;
        let task = self.ledger.task(run.task).map_err(err)?;
        let world = run.world.map_or_else(|| self.world.clone(), PathBuf::from);
        self.task(&task, depth, &world)
    }

    /// Whether the commands of `of` ran behind the shield, if the user had it on for any of them.
    fn shield(&mut self, depth: usize, of: SpendOf<'_>) -> Result<(), Failure> {
        if let Some(told) = self.ledger.shields_of(of).map_err(err)?.told(Lang::En) {
            self.field(depth, "shield", told);
        }
        Ok(())
    }

    /// What `of` spent and, but for a Task's many runs, request by request; nothing when it made
    /// no request.
    fn spend(&mut self, depth: usize, of: SpendOf<'_>, name: &str) -> Result<(), Failure> {
        let total = self.ledger.spend(of).map_err(err)?;
        if total.requests == 0 {
            return Ok(());
        }
        let each = match of {
            SpendOf::Task(_) => String::new(),
            _ => format!(
                "\n{}",
                budget::requests(&self.ledger.spend_rows(of).map_err(err)?)
            ),
        };
        self.field(
            depth,
            "spend",
            format!("{name}: {}{each}", budget::spend(&total)),
        );
        Ok(())
    }

    /// Which model of its role's chain a run was, and the attempts before it.
    fn attempts(&mut self, run: &Run, depth: usize) -> Result<(), Failure> {
        if run.chain.len() < 2 && run.retry_of.is_none() {
            return Ok(());
        }
        let mut before = Vec::new();
        let mut at = run.retry_of;
        while let Some(id) = at {
            let r = self.ledger.run(id).map_err(err)?;
            at = r.retry_of;
            before.push(r);
        }
        let chain: Vec<String> = run.chain.iter().map(|m| short_model(m)).collect();
        self.field(
            depth,
            "attempt",
            format!(
                "{} of {} on the chain {}",
                before.len() + 1,
                run.chain.len(),
                chain.join(" → ")
            ),
        );
        for r in before {
            self.field(
                depth,
                "retries",
                format!("{} · {} · model {}", r.id, ended(&r), short_model(&r.model)),
            );
        }
        Ok(())
    }

    /// A Task: its orders, how the dispatcher decided it, the Task above it and those under it,
    /// and its thread to the Vision.
    fn task(&mut self, task: &Task, depth: usize, world: &Path) -> Result<(), Failure> {
        let first = self.seen.insert(task.id.to_string());
        self.field(
            depth,
            "task",
            format!(
                "{} {:?} · {}{}",
                task.id,
                task.title,
                task.status,
                if first { "" } else { " (above)" }
            ),
        );
        if !first {
            return Ok(());
        }
        if let Some(role) = &task.role {
            self.field(
                depth,
                "orders",
                format!(
                    "role {role} (named when it was {})",
                    if task.created_by.is_some() {
                        "proposed"
                    } else {
                        "started"
                    }
                ),
            );
        }
        let agreed = self.ledger.agreed(task.id).map_err(err)?;
        self.brief(depth, &agreed.brief);
        for line in agreed.planned {
            self.field(depth, "planned", line);
        }
        for word in self.ledger.told(task.id).map_err(err)? {
            let w = word.word;
            let from = w.sent.as_ref();
            let from = from.map_or_else(String::new, |s| format!(", picked on {}", s.card));
            let told = format!("{} at {} · {}{from}", w.line(), w.at, w.id);
            self.field(depth, "told", told);
        }
        if !task.after.is_empty() {
            let mut deps = Vec::new();
            for &dep in &task.after {
                let d = self.ledger.task(dep).map_err(err)?;
                deps.push(format!("{} {:?} · {}", d.id, d.title, d.status));
            }
            self.field(depth, "after", deps.join("; "));
        }
        if let Some(start) = self.ledger.started(task.id).map_err(err)? {
            let by = match start.standing {
                Some(order) => self.order(order)?,
                None => "by the sovereign".into(),
            };
            let plans = match self.ledger.starts_what_it_plans(task.id).map_err(err)? {
                true => ", from a card that said that it starts what it plans",
                false => "",
            };
            let said = format!("{} {by} ({}){plans}", start.at, start.message);
            self.field(depth, "started", said);
        }
        for d in self.ledger.dispatches(task.id).map_err(err)? {
            let gate = d.gate.map_or_else(String::new, |g| format!(" · gate {g}"));
            let sent = match (d.standing, d.pick) {
                (Some(order), _) => format!("\nsent {}", self.order(order)?),
                (None, Some(pick)) => {
                    let p = self.ledger.part_pick(pick).map_err(err)?;
                    let how = if p.named {
                        "a card that named it"
                    } else {
                        "its card"
                    };
                    format!(
                        "\nsent under {pick}: you picked it at {} on {how}, for {}",
                        p.at, p.work
                    )
                }
                (None, None) => String::new(),
            };
            self.field(
                depth,
                "dispatch",
                format!(
                    "{} · {} at {} → {} ({}){gate}\n{}{sent}",
                    d.at,
                    d.decision,
                    d.autonomy,
                    d.role,
                    theseus_crew::Rule::describe(&d.rule),
                    d.reason.en()
                ),
            );
        }
        if let Some(at) = self.ledger.stopped_at(task.id).map_err(err)? {
            self.field(depth, "stopped", format!("by the sovereign · {at}"));
        }
        if let Some(of) = self.ledger.tries(task.id).map_err(err)? {
            let t = self.ledger.task(of).map_err(err)?;
            let text = format!(
                "{of} {:?} · {} · once more, at your word",
                t.title, t.status
            );
            self.field(depth, "tries", text);
        }
        if let Some(held) = self.ledger.held_to(task.id).map_err(err)? {
            if let Some(commit) = held.commit {
                self.field(
                    depth,
                    "world",
                    format!("as of commit {}", commit.get(..10).unwrap_or(&commit)),
                );
            }
            for rule in held.rules {
                self.field(depth, "held to", rule.reason(ALL_WORK));
            }
        }
        let children = self.ledger.children(task.id).map_err(err)?;
        if !children.is_empty() {
            let mut lines = Vec::new();
            for c in &children {
                let run = self.ledger.runs_of(c.id).map_err(err)?.pop();
                let by = run.map_or_else(
                    || c.role.clone().unwrap_or_else(|| "no crew yet".into()),
                    |r| format!("{} {}", r.role, r.id),
                );
                lines.push(format!("{} {:?} · {} · {by}", c.id, c.title, c.status));
            }
            self.field(depth, "subtasks", lines.join("\n"));
        }
        let told_at = self.ledger.held_to(task.id).map_err(err)?;
        let told_at = told_at.and_then(|held| held.commit);
        self.thread(depth, &task.serves, world, told_at.as_deref());
        if let Some(parent) = task.parent {
            let p = self.ledger.task(parent).map_err(err)?;
            match task.created_by {
                Some((exec, seq)) => {
                    self.line(
                        depth,
                        format!("◀ part of {parent} {:?}: proposed by {exec}#{seq}", p.title),
                    );
                    self.execution(exec, Some(seq), depth + 1)?;
                }
                None => {
                    self.line(depth, format!("◀ part of {parent} {:?}", p.title));
                    self.task(&p, depth + 1, world)?;
                }
            }
        }
        Ok(())
    }

    /// A standing order, and how the sovereign gave it.
    fn order(&self, id: ModeChangeId) -> Result<String, Failure> {
        let c = self.ledger.mode_change(id).map_err(err)?;
        let was = c.was.map_or_else(String::new, |m| format!(", from {m}"));
        Ok(format!(
            "by itself under {id}: the {} set {}{was} at {} with {}",
            c.who, c.mode, c.at, c.how
        ))
    }

    /// The Canon path from `serves` up to the Vision, or exactly where it fails to get there: as the
    /// World stood when the crew was told, at `told_at`. What became of `serves` since is said too.
    fn thread(&mut self, depth: usize, serves: &str, world: &Path, told_at: Option<&str>) {
        if Ship::is_blank(world) {
            let msg = format!("{serves} — there is no goal yet, and no World");
            return self.field(depth, "serves", msg);
        }
        let canon = self
            .canons
            .entry(world.to_path_buf())
            .or_insert_with(|| Canon::open(world).map_err(|e| e.to_string()));
        let canon = match canon {
            Ok(canon) => canon,
            Err(e) => {
                let msg = format!(
                    "{serves} — the World at {} cannot be read ({e}); the thread is not followed, and nothing is claimed about the Vision",
                    world.display()
                );
                self.field(depth, "serves", msg);
                return;
            }
        };
        let now = canon.bundle();
        let then = told_at.map(|commit| History::new(world).world(commit));
        let bundle = match &then {
            Some(Ok(then)) => then,
            _ => now,
        };
        let since = match (&then, bundle.read(serves), now.read(serves)) {
            (None, ..) | (_, None, _) => None,
            (Some(Err(e)), ..) => Some(format!("told by today's names: {e}")),
            (_, _, None) => Some("it is gone since".into()),
            (_, _, Some(c)) if c.status == Some(Status::Deprecated) => {
                Some("it was dropped since".into())
            }
            (_, Some(was), Some(c)) => (was.title != c.title).then(|| {
                format!(
                    "it is called {:?} now",
                    c.title.as_deref().unwrap_or(serves)
                )
            }),
        };
        let Some(goal) = bundle.read(serves) else {
            let msg = format!(
                "{serves} — not a concept in {}: the thread is broken at its first knot",
                world.display()
            );
            self.field(depth, "serves", msg);
            return;
        };
        let kind = [goal.ty.as_deref(), goal.horizon.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let title = goal.title.clone().unwrap_or_default();
        let why = bundle.why(serves).expect("the concept exists");
        let mut path = serves.to_owned();
        for hop in &why.hops {
            let t = bundle
                .read(hop.to.as_str())
                .and_then(|c| c.title.clone())
                .unwrap_or_default();
            let _ = write!(path, " ─{}→ {} {t:?}", hop.rel, hop.to);
        }
        let verdict = match why.end {
            ThreadEnd::Vision => format!("✓ reaches the Vision: {}", why.top()),
            ThreadEnd::Unreached => {
                let visions: Vec<String> = bundle
                    .concepts()
                    .filter(|c| c.is_vision())
                    .map(|c| c.id.to_string())
                    .collect();
                format!(
                    "✗ does NOT reach the Vision: the thread stops at {} and nothing above it leads on; this World's Vision is {}",
                    why.top(),
                    visions.join(", ")
                )
            }
            ThreadEnd::NoVision => format!(
                "✗ this World has no Vision; the thread stops at {}",
                why.top()
            ),
        };
        self.field(depth, "serves", format!("{serves} {title:?} ({kind})"));
        if let Some(since) = since {
            self.field(depth, "since", since);
        }
        self.field(depth, "thread", format!("{path}\n{verdict}"));
    }
}

/// How a run stands: running, or how it ended.
fn ended(run: &Run) -> String {
    let Some(stop) = &run.stop else {
        return "running".into();
    };
    let reason = stop["reason"].as_str().unwrap_or("?");
    match (reason, stop.get("error")) {
        ("error", Some(error)) => {
            let detail = Phrase::deserialize(&error["message"])
                .map_or_else(|_| String::new(), |m| format!(": {}", m.en()));
            format!(
                "ended (error: {}{detail})",
                error["kind"].as_str().unwrap_or("?")
            )
        }
        ("budget", _) => format!(
            "ended (budget: {})",
            budget::stopped(
                stop["turns"].as_u64().unwrap_or_default(),
                stop.get("spend"),
                Phrase::deserialize(&stop["set_by"]).ok().as_ref(),
            )
            .en()
        ),
        ("concluded", _) => match stop.pointer("/value/report/status").and_then(Value::as_str) {
            Some(status) => format!("ended (concluded, reported {status})"),
            None => "ended (concluded)".into(),
        },
        _ => format!("ended ({reason})"),
    }
}

fn short(text: &str) -> String {
    if text.chars().count() <= 120 {
        text.to_owned()
    } else {
        format!("{}…", text.chars().take(120).collect::<String>())
    }
}
