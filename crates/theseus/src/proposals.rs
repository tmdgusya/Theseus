//! Reviewing what crews propose to change in the World, and carrying the decision out
//! (spec/Canon.tla). A decision is a row in the ledger; the change itself is a commit in the
//! World's git, made through [`Canon`]. No transaction spans both, so an inscription goes in
//! steps, holding the pen: say in the ledger which files are about to be written, write and
//! commit them, then record the commit. Whoever takes the pen after a crash puts back files that
//! never got their commit, and finds a commit the ledger has not heard of by the mark it carries.
//!
//! What was decided goes into the logbook as a line of the [`OPERATOR`], citing the proposal. The
//! Captain's own lines cite answered petitions and nothing else (Logbook.tla
//! `CaptainNotForged`, and the trigger that keeps it), so this is not one.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use theseus_host::canon::{
    self, Approver, Author, Bundle, Canon, Change, ConceptId, Error as CanonError, Kept,
    ProposalState,
};
use theseus_host::ledger::{
    ALTERED, Base, Decider, Execution, Hold, Inscription, Ledger, Origin, Proposal, ProposalAuthor,
    ProposalId, Verdict, content_hash, held, read_older, revealed, waiting,
};
use theseus_host::{Completion, Engine, GoalOrder, GoalStep, Grant, Launch, RunOutcome};
use theseus_tui::Reply;

use crate::helm::OPERATOR;
use crate::print::{inline, under};
use crate::{Shared, lock};

/// [`Scribe::patience`] of a command that somebody waits for at a prompt.
pub const PATIENCE: Duration = Duration::from_secs(3);
/// How every script that proposes the sovereign's own word about a goal begins.
const GOAL: &str = "// The sovereign";
/// Why a goal is proposed; what became of one that was set says so in [`because`].
const SET: &str = "The sovereign set this goal.";
/// Longest name of a goal's file, in characters.
const NAME: usize = 48;

fn text(e: impl std::fmt::Display) -> String {
    crate::words::error(e)
}

pub fn parse_id(s: &str) -> Result<ProposalId, String> {
    let n = s.strip_prefix("proposal/").unwrap_or(s);
    n.parse()
        .map(ProposalId)
        .map_err(|_| format!("not a proposal: {s:?}"))
}

/// A decision typed as a command, without its slash: `approve proposal/3`, or `reject proposal/3
/// too long`. The verb and the words after the proposal are for [`Scribe::decide`].
pub fn typed(command: &str) -> Option<(ProposalId, &str, &str)> {
    let (verb, rest) = command.trim().split_once(' ')?;
    let rest = rest.trim_start();
    let (id, words) = rest.split_once(' ').unwrap_or((rest, ""));
    let id = parse_id(id).ok()?;
    matches!(verb, "approve" | "reject").then_some((id, verb, words))
}

/// Where proposals are decided: one ledger and the World it serves.
pub struct Scribe<'a> {
    pub db: &'a Path,
    pub world: &'a Path,
    pub sink: &'a Shared,
    /// How long to wait for another process that is writing to the World.
    pub patience: Duration,
}

/// A decision on record, and the hold on its proposal until it is carried out.
#[must_use = "the decision is recorded and not carried out"]
pub struct Decided {
    pub id: ProposalId,
    pub verdict: Verdict,
    target: String,
    _hold: Hold,
}

impl Decided {
    /// Where the change stands before anything is carried out.
    pub fn stands(&self) -> String {
        let target = &self.target;
        match self.verdict {
            Verdict::Approved => {
                format!("The change to {target} is approved. I am writing it into the World.")
            }
            Verdict::Rejected => format!("The change to {target} is rejected. Nothing changed"),
        }
    }
}

/// How an approved change fared.
enum End {
    Applied(String),
    /// It no longer fits, for good.
    Refused(String),
    /// Not this time.
    Failed(String),
}

/// Why an inscription stopped: the Canon's word, or the ledger's.
enum Stop {
    Canon(CanonError),
    Ledger(String),
}

impl From<CanonError> for Stop {
    fn from(e: CanonError) -> Stop {
        Stop::Canon(e)
    }
}

impl Scribe<'_> {
    fn engine(&self) -> Result<Engine, String> {
        crate::engine(self.db, self.world, self.sink).map_err(text)
    }

    /// The spec's action, by its name, for the event stream (and the crash tests).
    fn emit(&self, action: &str, id: ProposalId) {
        let event = json!({ "event": action, "proposal": id.to_string() });
        lock(self.sink).emit(None, &event);
    }

    /// What the sovereign typed for `id` on the bridge: `approve`, `reject`, `reject <why>`, or
    /// `try again` for one that is approved and did not reach the World.
    pub fn answer(&self, id: ProposalId, said: &str) -> Result<Decided, String> {
        let said = said.trim();
        let (verb, words) = said.split_once([' ', ':']).unwrap_or((said, ""));
        self.decide(id, verb, words)
    }

    /// Records the sovereign's decision: `verb` and what was said after it. That is quick;
    /// [`Scribe::end`] does what follows from it.
    pub fn decide(&self, id: ProposalId, verb: &str, words: &str) -> Result<Decided, String> {
        if !self.db.exists() {
            return Err("nothing was proposed yet".into());
        }
        match (verb, words.trim_start_matches(':').trim()) {
            ("approve", "") | ("try", "again") => self.approve(id),
            ("approve", _) => Err(
                "an approval takes the change as it is written; to have it changed, reject it and say why"
                    .into(),
            ),
            ("reject", why) => self.reject(id, Some(why).filter(|w| !w.is_empty())),
            _ => Err("say approve, or reject and why".into()),
        }
    }

    /// An approval, or another try for an approved one that did not get into the World.
    pub fn approve(&self, id: ProposalId) -> Result<Decided, String> {
        let ledger = Ledger::open(self.db).map_err(text)?;
        let p = ledger.proposal(id).map_err(text)?;
        match &p.decision {
            Some(_) if p.unfinished() => {}
            Some(d) => return Err(format!("{id} is already {}", d.verdict)),
            None if p.baseless() => {
                return Err(format!(
                    "{id} cannot be approved: it is from before Theseus kept the text a change was made against, so nobody can tell whether {} changed since. Reject it, and have it proposed again",
                    p.target
                ));
            }
            None => {}
        }
        let hold = self.hold(id)?;
        if p.decision.is_none() {
            ledger
                .decide_proposal(id, Verdict::Approved, Decider::Human, None)
                .map_err(text)?;
            self.emit("Approve", id);
        }
        Ok(Decided {
            id,
            verdict: Verdict::Approved,
            target: p.target,
            _hold: hold,
        })
    }

    fn reject(&self, id: ProposalId, reason: Option<&str>) -> Result<Decided, String> {
        let ledger = Ledger::open(self.db).map_err(text)?;
        let p = ledger.proposal(id).map_err(text)?;
        if let Some(d) = p.decision {
            return Err(format!("{id} is already {}", d.verdict));
        }
        let hold = self.hold(id)?;
        ledger
            .decide_proposal(id, Verdict::Rejected, Decider::Human, reason)
            .map_err(text)?;
        self.emit("Reject", id);
        Ok(Decided {
            id,
            verdict: Verdict::Rejected,
            target: p.target,
            _hold: hold,
        })
    }

    /// Takes `id` for as long as it is worked on, so that nobody else does and every bridge can
    /// tell that somebody is at it.
    fn hold(&self, id: ProposalId) -> Result<Hold, String> {
        Hold::take(self.db, &id)
            .map_err(|e| format!("{id}: {e}"))?
            .map_err(|who| format!("{id} is being written into the World by {who}"))
    }

    /// Carries out what was decided: an approved change is written into the World, and the logbook
    /// is told. This takes as long as the hooks of the World's git do.
    pub fn end(&self, decided: Decided) -> Reply {
        let mut engine = self.engine()?;
        let id = decided.id;
        if decided.verdict == Verdict::Approved {
            return self.carry_out(&mut engine, id);
        }
        // for the logbook line alone; without a git repository there is no pen to take
        let canon = Canon::open(self.world).ok();
        let _pen = canon.and_then(|c| c.pen(self.patience).ok());
        let told = self.tell(&mut engine, id);
        said(Ok(decided.stands()), told)
    }

    /// Takes up what an earlier process left between a decision and its end. Says how each went.
    pub fn finish(&self) -> Vec<Reply> {
        if let Err(e) = self.finish_goals() {
            return vec![Err(e)];
        }
        let left = || -> Result<Vec<ProposalId>, String> {
            let Some(ledger) = Ledger::open_existing(self.db).map_err(text)? else {
                return Ok(Vec::new());
            };
            let mut left = Vec::new();
            for p in ledger.proposals().map_err(text)? {
                let own = p.author == ProposalAuthor::Human && p.decision.is_none();
                if own || p.unfinished() || self.untold(&ledger, &p)? {
                    left.push(p.id);
                }
            }
            Ok(left)
        };
        let left = match left() {
            Ok(left) if left.is_empty() => return Vec::new(),
            Ok(left) => left,
            Err(e) => return vec![Err(e)],
        };
        let mut engine = match self.engine() {
            Ok(engine) => engine,
            Err(e) => return vec![Err(e)],
        };
        left.into_iter()
            .filter_map(|id| self.finish_one(&mut engine, id).transpose())
            .collect()
    }

    fn finish_one(&self, engine: &mut Engine, id: ProposalId) -> Result<Option<String>, String> {
        // somebody is at it now, and it is theirs to end
        if held(self.db, &id).is_some() {
            return Ok(None);
        }
        let _hold = self.hold(id)?;
        let p = engine.ledger.proposal(id).map_err(text)?;
        if p.decision.is_none() {
            self.captain_approves(&engine.ledger, id)?;
        } else if !p.unfinished() {
            return self.tell(engine, id).map(|()| None);
        }
        self.carry_out(engine, id).map(Some)
    }

    // ── goals ───────────────────────────────────────────────────────────────────

    /// `/goal`: the sovereign's words become a Goal that serves the Vision.
    pub fn goal(&self, words: &str) -> Reply {
        let order = GoalOrder::parse(words)?;
        self.own_word(SET, |bundle| goal(bundle, &order))
    }

    /// `/goal done`, `/goal drop` and `/goal reopen`: where a goal stands now (Goals.tla). The
    /// page stays, and git keeps what it said before.
    pub fn step(&self, id: &str, step: GoalStep) -> Reply {
        self.own_word(because(step), |bundle| {
            if let Some(why) = no_step(bundle, id, step) {
                return Err(why);
            }
            let page = ConceptId::new(id).map_err(text)?;
            let after = canon::goal_in_state(bundle, &page, step.state()).ok_or_else(|| {
                format!("I cannot change the state in {id} by itself: its header is written in an unusual way")
            })?;
            Ok(json!({ "op": "update", "id": id, "text": after }))
        })
    }

    /// A change in the sovereign's own name, proposed and carried out. They are the author, so by
    /// Canon.tla `NoSelfApproval` it is the Captain who approves it.
    fn own_word(&self, why: &str, change: impl FnOnce(&Bundle) -> Result<Value, String>) -> Reply {
        let mut engine = self.engine()?;
        let canon = engine
            .canon
            .clone()
            .ok_or_else(|| format!("there is no World at {}", self.world.display()))?;
        let change = change(canon.bundle())?;
        engine.author = ProposalAuthor::Human;
        let code = format!(
            "// {why}\nreturn await canon.propose({change}, {});\n",
            Value::from(why)
        );
        let id = match self.operate(&mut engine, "canon.propose", code)? {
            Value::String(id) => parse_id(&id)?,
            other => return Err(format!("canon.propose returned {other}, not a proposal")),
        };
        let _hold = self.hold(id)?;
        self.captain_approves(&engine.ledger, id)?;
        self.carry_out(&mut engine, id)
    }

    /// Goals a crash cut off before they were proposed go on, still in the sovereign's name. One
    /// that a living process works on is left to it.
    fn finish_goals(&self) -> Result<(), String> {
        let Some(ledger) = Ledger::open_existing(self.db).map_err(text)? else {
            return Ok(());
        };
        for id in ledger.resumable().map_err(text)? {
            if !is_goal(&ledger.execution(id).map_err(text)?) || held(self.db, &id).is_some() {
                continue;
            }
            let mut engine = self.engine()?;
            engine.author = ProposalAuthor::Human;
            engine.grant = Grant::only(["canon.propose"]);
            let _hold = Hold::execution(self.db, id).map_err(text)?;
            engine.run(id).map_err(text)?;
        }
        Ok(())
    }

    /// Runs `code`, which may call `grant` alone, for the operator, and returns what it returned. A
    /// crash may have left the same code half run; then that execution goes on.
    fn operate(
        &self,
        engine: &mut Engine,
        grant: &'static str,
        code: String,
    ) -> Result<Value, String> {
        engine.grant = Grant::only([grant]);
        let mut left = None;
        for id in engine.ledger.resumable().map_err(text)? {
            let e = engine.ledger.execution(id).map_err(text)?;
            if e.role == OPERATOR && e.code == code {
                left = Some(id);
            }
        }
        let id = match left {
            Some(id) => id,
            None => engine
                .start(Launch {
                    code,
                    origin: Origin::Waking,
                    role: OPERATOR.into(),
                    model: None,
                    run_id: None,
                })
                .map_err(text)?,
        };
        let _hold = Hold::execution(self.db, id).map_err(text)?;
        match engine.run(id).map_err(text)? {
            RunOutcome::Done {
                completion: Completion::Return(v),
                ..
            } => Ok(v),
            RunOutcome::Failed { error, .. } => Err(error.message),
            other => Err(format!("{id} did not end: {other:?}")),
        }
    }

    fn captain_approves(&self, ledger: &Ledger, id: ProposalId) -> Result<(), String> {
        let decided = ledger.decide_proposal(id, Verdict::Approved, Decider::Captain, None);
        if let Err(e) = decided {
            // someone else may just have taken it up; then it only has to be carried out
            let p = ledger.proposal(id).map_err(text)?;
            return match p.decision {
                Some(d) if d.verdict == Verdict::Approved => Ok(()),
                _ => Err(e.to_string()),
            };
        }
        self.emit("Approve", id);
        Ok(())
    }

    // ── inscription ─────────────────────────────────────────────────────────────

    /// Inscribes an approved proposal, tells the logbook, and says how it went.
    fn carry_out(&self, engine: &mut Engine, id: ProposalId) -> Reply {
        let mut canon = Canon::open(self.world).map_err(text)?;
        let (end, _pen) = match canon.pen(self.patience) {
            Ok(pen) => (self.inscribe(&engine.ledger, &mut canon, id)?, Some(pen)),
            Err(e) => (End::Failed(e.to_string()), None),
        };
        let p = engine.ledger.proposal(id).map_err(text)?;
        // another process may have ended it while this one waited for the pen
        if let End::Failed(why) = &end
            && p.unfinished()
            && !matches!(&p.inscription, Some((Inscription::Failed(last), _)) if last == why)
        {
            let failed = Inscription::Failed(why.clone());
            engine
                .ledger
                .record_inscription(id, &failed)
                .map_err(text)?;
        }
        let told = self.tell(engine, id);
        let own = p.author == ProposalAuthor::Human;
        let but = altered(&engine.ledger, &canon, id).map(|but| format!(". {but}"));
        let but = but.unwrap_or_default();
        let reply = match end {
            End::Applied(commit) if own => Ok(format!(
                "{}. It is in {}, commit {}{but}",
                match step_of(&p) {
                    None => "Your goal is set, and new work can serve it",
                    Some(GoalStep::Reach) => "The goal is reached",
                    Some(GoalStep::Drop) => "The goal is dropped",
                    Some(GoalStep::Reopen) => "The goal is under way again",
                },
                p.target,
                short(&commit)
            )),
            End::Applied(commit) => Ok(format!(
                "The change is approved, and {} is in the World: commit {}{but}",
                p.target,
                short(&commit)
            )),
            End::Refused(why) => Err(format!(
                "The change to {} was not applied: {why}. Nothing changed, and it is closed; ask for it again if you still want it",
                p.target
            )),
            End::Failed(why) => Err(format!(
                "The change to {} is approved, but it is not in the World yet: {why}. It still waits for you, to try again",
                p.target
            )),
        };
        said(reply, told)
    }

    /// Canon.tla from `TakePen` to `Record` or `Refuse`. The caller holds the pen.
    fn inscribe(&self, ledger: &Ledger, canon: &mut Canon, id: ProposalId) -> Result<End, String> {
        if let Err(e) = mend(ledger, canon) {
            return Ok(End::Failed(e));
        }
        let p = ledger.proposal(id).map_err(text)?;
        match &p.inscription {
            Some((Inscription::Applied { commit }, _)) => return Ok(End::Applied(commit.clone())),
            Some((Inscription::Refused(why), _)) => return Ok(End::Refused(why.clone())),
            _ => {}
        }
        let decision = p.decision.as_ref().ok_or("it is not decided")?;
        let record = |commit: String| {
            self.emit("Inscribe", id);
            let applied = Inscription::Applied {
                commit: commit.clone(),
            };
            ledger.record_inscription(id, &applied).map_err(text)?;
            self.emit("Record", id);
            Ok(End::Applied(commit))
        };
        match canon.inscribed(&decision.mark) {
            Ok(Some(commit)) => return record(commit),
            Ok(None) => {}
            Err(e) => return Ok(End::Failed(e.to_string())),
        }
        let kept = canon.restore(Kept {
            change: change(&p)?,
            rationale: p.rationale.clone(),
            by: match p.author {
                ProposalAuthor::Crew => Author::Crew,
                ProposalAuthor::Captain => Author::Captain,
                ProposalAuthor::Human => Author::Human,
            },
            sovereign: p.sovereign,
            base: match &p.base {
                Base::Text(text) => Some(text.clone()),
                Base::Absent | Base::Unknown => None,
            },
        });
        let approver = match decision.by {
            Decider::Captain => Approver::Captain,
            Decider::Human => Approver::Human,
        };
        canon.approve(kept, approver).map_err(text)?;
        // git reads the work tree as it is now; the closure must not borrow the Canon it is given to
        let tree = Canon::open(self.world).map_err(text)?;
        let written = canon.inscribe_marked(kept, Some(&decision.mark), |files| {
            for (file, _) in files {
                tree.require_clean(file)?;
            }
            let files = files
                .iter()
                .map(|(file, text)| (file.to_string(), content_hash(text.as_bytes())))
                .collect();
            ledger
                .record_inscription(id, &Inscription::Begun(files))
                .map_err(|e| Stop::Ledger(e.to_string()))?;
            self.emit("Write", id);
            Ok(())
        });
        let stopped = match written {
            Ok(commit) => return record(commit),
            Err(Stop::Ledger(e)) => return Err(e),
            Err(Stop::Canon(e)) => e,
        };
        // a git that outlived a crash may have finished the commit just now
        if let Ok(Some(commit)) = canon.inscribed(&decision.mark) {
            return record(commit);
        }
        let why = stopped.to_string();
        let refused = canon
            .proposal(kept)
            .is_some_and(|p| matches!(p.state, ProposalState::Rejected(_)));
        if !refused {
            return Ok(End::Failed(why));
        }
        let refusal = Inscription::Refused(why.clone());
        ledger.record_inscription(id, &refusal).map_err(text)?;
        self.emit("Refuse", id);
        Ok(End::Refused(why))
    }

    // ── logbook ─────────────────────────────────────────────────────────────────

    /// The logbook has not heard where `p` stands.
    fn untold(&self, ledger: &Ledger, p: &Proposal) -> Result<bool, String> {
        let Some(at) = p.settled_at() else {
            return Ok(false);
        };
        let told = ledger.told_of(p.id, OPERATOR).map_err(text)?;
        Ok(told.is_none_or(|told| told.as_str() < at))
    }

    /// Writes where `id` stands into the logbook, once. The words that are somebody's own (the
    /// reason, the path) are filled in from the record it cites.
    fn tell(&self, engine: &mut Engine, id: ProposalId) -> Result<(), String> {
        let p = engine.ledger.proposal(id).map_err(text)?;
        let Some(decision) = p
            .decision
            .as_ref()
            .filter(|_| matches!(self.untold(&engine.ledger, &p), Ok(true)))
        else {
            return Ok(());
        };
        let again = engine.ledger.told_of(id, OPERATOR).map_err(text)?.is_some();
        let what = format!("{id}, to {} {{{id}.target}}", p.op());
        let head = match (decision.verdict, p.author, again) {
            (_, _, true) => format!("Tried again: {what}"),
            (Verdict::Rejected, ..) => format!("The sovereign rejected {what}"),
            (_, ProposalAuthor::Human, _) => {
                let did = match step_of(&p) {
                    None => "set a goal",
                    Some(GoalStep::Reach) => "said a goal is reached",
                    Some(GoalStep::Drop) => "dropped a goal",
                    Some(GoalStep::Reopen) => "took up a goal again",
                };
                format!("The sovereign {did}: {{{id}.target}}")
            }
            _ => format!("The sovereign approved {what}"),
        };
        let tail = match (&p.inscription, &decision.reason) {
            (Some((Inscription::Applied { commit }, _)), _) => {
                let canon = Canon::open(self.world).ok();
                let but = canon.and_then(|c| altered(&engine.ledger, &c, id));
                // braces would be read as a place to fill in
                let but = but.map(|b| format!(" {}.", b.replace(['{', '}'], "?")));
                let but = but.unwrap_or_default();
                format!(". It is in the World: commit {}.{but}", short(commit))
            }
            (Some((Inscription::Refused(_), _)), _) => {
                format!(". It was not applied: {{{id}.error}}.")
            }
            (Some((Inscription::Failed(_), _)), _) => {
                format!(". It is not in the World yet: {{{id}.error}}.")
            }
            (_, Some(_)) => format!(": {{{id}.reason}}"),
            _ => ".".into(),
        };
        let line = json!({
            "kind": "decision",
            "text": format!("{head}{tail}"),
            "cites": [id.to_string()],
        });
        let code = format!("// What became of {id}.\nreturn await log.write({line});\n");
        self.operate(engine, "log.write", code).map(|_| ())
    }
}

/// `reply`, and that the logbook did not hear of it when it did not.
fn said(reply: Reply, told: Result<(), String>) -> Reply {
    let Err(e) = told else { return reply };
    let missing = format!("the logbook has no line of it yet: {e}");
    match reply {
        Ok(said) => Ok(format!("{said}; {missing}")),
        Err(said) => Err(format!("{said}; {missing}")),
    }
}

/// Whether `e` is a goal the sovereign set. Its script carries their words, so nobody but
/// [`Scribe::finish`] takes it up.
pub fn is_goal(e: &Execution) -> bool {
    e.role == OPERATOR && e.code.starts_with(GOAL)
}

/// Puts back every file a crash left written without its commit: one that reads exactly as an
/// unfinished inscription said it would, and that git does not have so. Anything else on disk is
/// somebody's own. The caller holds the pen.
fn mend(ledger: &Ledger, canon: &Canon) -> Result<(), String> {
    for p in ledger.proposals().map_err(text)? {
        if !p.unfinished() {
            continue;
        }
        for (file, hash) in ledger.begun(p.id).map_err(text)?.into_iter().flatten() {
            let id = ConceptId::new(&file).map_err(text)?;
            let ours = std::fs::read(canon.bundle().root().join(&file))
                .is_ok_and(|bytes| content_hash(&bytes) == hash);
            if ours && canon.require_clean(&id).is_err() {
                canon.put_back(&id).map_err(text)?;
            }
        }
    }
    Ok(())
}

/// That the commit of `id` does not hold what was approved, if it does not: a git hook or a filter
/// may write the files again on their way.
pub fn altered(ledger: &Ledger, canon: &Canon, id: ProposalId) -> Option<String> {
    let p = ledger.proposal(id).ok()?;
    let Some((Inscription::Applied { commit }, _)) = &p.inscription else {
        return None;
    };
    // a commit an earlier attempt left may be the one that was found
    let mut meant: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (file, hash) in ledger.begun(id).ok()?.into_iter().flatten() {
        meant.entry(file).or_default().push(hash);
    }
    let same = |file: &str, hashes: &[String]| {
        let id = ConceptId::new(file).map_err(text)?;
        let has = canon.committed(commit, &id).map_err(text)?;
        // git may give every line the ending this machine uses
        let is = |text: &str| hashes.contains(&content_hash(text.as_bytes()));
        Ok::<_, String>(is(&has) || is(&has.replace("\r\n", "\n")))
    };
    let files: Vec<&str> = (meant.iter())
        .filter(|(file, hashes)| same(file, hashes) != Ok(true))
        .map(|(file, _)| file.as_str())
        .collect();
    (!files.is_empty()).then(|| {
        format!(
            "{ALTERED}: a git hook or filter changed {} on the way, so read it as it is now",
            files.join(" and ")
        )
    })
}

fn change(p: &Proposal) -> Result<Change, String> {
    Change::from_fields(|name| p.change[name].as_str())
}

fn short(commit: &str) -> &str {
    commit.get(..10).unwrap_or(commit)
}

/// Why a step of a goal is proposed. [`step_of`] reads it back.
fn because(step: GoalStep) -> &'static str {
    match step {
        GoalStep::Reach => "The sovereign said this goal is reached.",
        GoalStep::Drop => "The sovereign dropped this goal.",
        GoalStep::Reopen => "The sovereign took up this goal again.",
    }
}

/// The step an own word of the sovereign's was; `None`: it set the goal.
fn step_of(p: &Proposal) -> Option<GoalStep> {
    GoalStep::ALL
        .into_iter()
        .find(|s| p.rationale == because(*s))
}

/// Why `step` makes no sense for the page `id`, in words for its card.
pub fn no_step(bundle: &Bundle, id: &str, step: GoalStep) -> Option<String> {
    let Some(goal) = bundle.read(id) else {
        return Some(format!("there is no {id}"));
    };
    if !goal.is_type("Goal") || goal.is_vision() {
        return Some(format!("{id} is not a goal"));
    }
    let state = goal.state.as_deref();
    match step {
        GoalStep::Reopen if !goal.is_over() => Some("it is under way already".into()),
        GoalStep::Reach | GoalStep::Drop if state == Some("done") => {
            Some("it is reached already".into())
        }
        GoalStep::Reach | GoalStep::Drop if goal.is_over() => Some("it is dropped already".into()),
        _ => None,
    }
}

/// The creation of the Goal `order` says: under way, and serving the Vision.
fn goal(bundle: &Bundle, order: &GoalOrder) -> Result<Value, String> {
    let words = &order.words;
    let vision = bundle
        .concepts()
        .find(|c| c.is_type("World"))
        .or_else(|| bundle.concepts().find(|c| c.is_vision()))
        .ok_or("this World has no Vision yet for a goal to serve")?;
    let mut name = String::new();
    for word in words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let word = word.to_lowercase();
        if !name.is_empty() && name.chars().count() + 1 + word.chars().count() > NAME {
            break;
        }
        if !name.is_empty() {
            name.push('-');
        }
        name.extend(word.chars().take(NAME));
    }
    if name.is_empty() || name == "index" || name == "log" {
        name = "goal".into();
    }
    let path = (1..)
        .map(|n| match n {
            1 => format!("goals/{name}.md"),
            n => format!("goals/{name}-{n}.md"),
        })
        .find(|path| !bundle.contains_file(path))
        .expect("some number is free");
    let id = ConceptId::new(&path).map_err(text)?;
    let at = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    let horizon = if order.soon { "voyage" } else { "epoch" };
    let mut more = String::new();
    if let Some(day) = &order.by {
        let _ = writeln!(more, "  due: {day}");
    }
    let mut body = prose(words);
    if let Some(when) = &order.done_when {
        let _ = writeln!(more, "  measures:\n    - {}", Value::from(when.as_str()));
        let _ = write!(body, "\n\nDone when: {}", prose(when));
    }
    let page = format!(
        "---\ntype: Goal\ntitle: {}\nstatus: draft\ngenerated: {{by: \"human:owner\", at: \"{at}\"}}\ntheseus:\n  horizon: {horizon}\n  state: active\n{more}  relations:\n    - {{rel: serves, to: {}}}\n---\n\n{body}\n",
        Value::from(words.as_str()),
        Value::from(vision.id.relative_from(&id)),
    );
    Ok(json!({ "op": "create", "id": path, "text": page }))
}

/// Words as Markdown that reads as those words: what they say is never a link or a heading.
fn prose(words: &str) -> String {
    let mut out = String::new();
    for c in words.chars() {
        if "\\`*_[]()<>#|~&".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `proposal/3 · update goals/x.md · waits for you`.
pub fn headline(p: &Proposal) -> String {
    let stands = match (&p.decision, &p.inscription) {
        (None, _) => "waits for you".to_owned(),
        (Some(d), _) if d.verdict == Verdict::Rejected => format!("rejected at {}", d.at),
        (_, Some((Inscription::Applied { commit }, at))) => {
            format!("in the World since {at}, commit {}", short(commit))
        }
        (_, Some((Inscription::Refused(_), at))) => format!("approved, refused at {at}"),
        _ => "approved, not in the World yet".into(),
    };
    format!("{} · {} {} · {stands}", p.id, p.op(), p.target)
}

/// What is known of a proposal besides its headline, field by field.
pub fn facts(p: &Proposal) -> Vec<(&'static str, String)> {
    let mut out = vec![("because", p.rationale.clone())];
    if p.sovereign {
        let whose = "Philosophy or the Vision: only the sovereign approves it (charter article 1)";
        out.push(("touches", whose.into()));
    }
    if let Some(d) = &p.decision {
        let by = match d.by {
            Decider::Human => "the sovereign",
            Decider::Captain => "the Captain",
        };
        let why = d.reason.as_ref().map(|r| format!(": {r}"));
        let why = why.unwrap_or_default();
        out.push(("decided", format!("{} by {by} at {}{why}", d.verdict, d.at)));
    }
    if let Some((Inscription::Refused(why) | Inscription::Failed(why), _)) = &p.inscription {
        out.push(("stopped", why.clone()));
    }
    out
}

/// The change as lines to read: `+` comes, `-` goes.
pub fn diff(p: &Proposal) -> Result<String, String> {
    let base = match &p.base {
        Base::Text(text) => text.as_str(),
        Base::Absent => "",
        Base::Unknown if p.op() == "create" => "",
        Base::Unknown => return Ok("the text it was made against was not kept".into()),
    };
    // what is approved is shown whole: a character that cannot be seen is spelled
    let after = change(p)?.after(base);
    Ok(revealed(&canon::diff_text(base, &after)))
}

/// `theseus proposals`: what waits for the sovereign. The ledger at `db` may be one that an older
/// Theseus wrote: it has the proposals, and no decisions.
pub fn list(db: &Path) -> Result<String, String> {
    let all = read_older(db).and_then(|conn| waiting(&conn));
    let mut out = String::new();
    for p in &all.map_err(text)? {
        let mark = if p.sovereign {
            " · only you may approve it"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "{} · {} {} · {}#{}{mark}\n    {}",
            p.id,
            p.op(),
            inline(&p.target),
            p.execution,
            p.seq,
            under(&p.rationale, "    ")
        );
        match &p.inscription {
            Some((Inscription::Failed(why), _)) => {
                let _ = writeln!(out, "    approved, not in the World yet: {}", inline(why));
            }
            _ if p.unfinished() => out.push_str("    approved, not in the World yet\n"),
            _ => {}
        }
    }
    if out.is_empty() {
        return Ok("no changes to the World are waiting for you\n".into());
    }
    out.push_str("\ntheseus why proposal/N shows one with its diff; theseus approve or theseus reject decides it\n");
    Ok(out)
}
