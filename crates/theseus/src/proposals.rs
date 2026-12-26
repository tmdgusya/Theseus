//! Reviewing what crews propose to change in the World, and carrying the decision out
//! (spec/Canon.tla). A decision is a row in the ledger; the change itself is a commit in the
//! World's git, made through [`Canon`]. No transaction spans both, so an inscription goes in
//! steps, holding the pen: say in the ledger which files are about to be written, write and
//! commit them, then record the commit. Whoever takes the pen after a crash puts back files that
//! never got their commit, and finds a commit the ledger has not heard of by the mark it carries.
//!
//! The sovereign's pick is the only thing asked of them about a change. If the change says what they
//! want, it also verifies the page, with a second commit before the proposal ends in the ledger, so
//! a crash between the two is taken up like any other (`Vouch`).
//!
//! The ledger writes the decision into the logbook with the captain's signature. What became of an
//! approved change is a line of the [`OPERATOR`], citing the proposal.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use theseus_genesis::{Rules, Stands};
use theseus_host::canon::{
    self, Approver, Author, Bundle, Canon, Change, ConceptId, Error as CanonError, Kept,
    ProposalState, Verifier, Vouch, Way,
};
use theseus_host::ledger::files;
use theseus_host::ledger::{
    Base, CAPTAIN, Decider, Execution, Hold, Inscription, KeptRule, Ledger, OfferId, Origin,
    PickedPage, Proposal, ProposalAuthor, ProposalId, RulePick, RuleWords, Seen, Verdict,
    content_hash, held, read_older, revealed, waiting,
};
use theseus_host::{Completion, Engine, GoalOrder, GoalStep, Grant, Launch, RunOutcome};
use theseus_lang::{Lang, Phrase};

use crate::helm::OPERATOR;
use crate::print::{inline, under};
use crate::words::{Came, Wrong, joined};
use crate::{Shared, lock};

/// [`Scribe::patience`] of a command that somebody waits for at a prompt.
pub const PATIENCE: Duration = Duration::from_secs(3);
/// The name the sovereign verifies under, as in [`theseus_genesis`].
const OWNER: &str = "owner";
/// Why a goal is proposed; what became of one that was set says so in [`because`]. The script that
/// proposes either begins with it.
const SET: &str = "The sovereign set this goal.";
/// How the script begins that proposes a rule the sovereign picked; the card follows.
const PICKED: &str = "// The sovereign holds work to this from now on, by their pick on ";
/// How the one begins that drops a rule.
const FORGOTTEN: &str = "// The sovereign dropped this rule.";
/// How the script begins that tells of a page put back at a pick; the pick follows.
const RESTORED: &str =
    "// The page of a rule reads again as the sovereign decided it, by their pick on ";
/// Longest name of a goal's file, in characters.
const NAME: usize = 48;

fn text(e: impl Into<Wrong>) -> Wrong {
    e.into()
}

pub fn parse_id(s: &str) -> Result<ProposalId, Wrong> {
    let n = s.strip_prefix("proposal/").unwrap_or(s);
    n.parse()
        .map(ProposalId)
        .map_err(|_| Phrase::of(|l| l.scribe.not_a_change(&s)).into())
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
    pub fn stands(&self) -> Phrase {
        Phrase::of(|l| match self.verdict {
            Verdict::Approved => l.scribe.will_write(&self.target),
            Verdict::Rejected => l.scribe.is_rejected(&self.target),
        })
    }
}

/// What [`Scribe::clear`] did before a page could be written.
#[derive(Default)]
struct Cleared {
    /// Somebody's text went into git first.
    found: bool,
    /// The page reads as decided again, by a commit.
    restored: bool,
}

impl Cleared {
    /// `reply`, and what became of the text that was there.
    fn told(self, reply: Came) -> Came {
        let Self { found: true, .. } = self else {
            return reply;
        };
        match reply {
            Ok(said) => Ok(Phrase::with(|lang| lang.scribe.found_first(&said.is(lang)))),
            Err(e) => Err(e.with(|lang, said| lang.scribe.found_first(&said))),
        }
    }
}

/// How an approved change fared.
enum End {
    Applied,
    /// It no longer fits, for good.
    Refused(Phrase),
    /// Not this time.
    Failed(Phrase),
    /// Not while git's records are locked or gone.
    Halted(Phrase),
}

impl From<theseus_host::canon::Error> for End {
    fn from(e: theseus_host::canon::Error) -> End {
        match e {
            theseus_host::canon::Error::Halted(why) => End::Halted(why),
            e => End::Failed(Phrase::with(|lang| e.said(lang))),
        }
    }
}

/// Why an inscription stopped: the Canon's word, or the ledger's.
enum Stop {
    Canon(CanonError),
    Ledger(Wrong),
}

impl From<CanonError> for Stop {
    fn from(e: CanonError) -> Stop {
        Stop::Canon(e)
    }
}

impl Scribe<'_> {
    fn engine(&self) -> Result<Engine, Wrong> {
        crate::engine(self.db, self.world, self.sink)
    }

    /// The spec's action, by its name, for the event stream (and the crash tests).
    fn emit(&self, action: &str, id: ProposalId) {
        let event = json!({ "event": action, "proposal": id.to_string() });
        lock(self.sink).emit(None, &event);
    }

    /// What the sovereign typed for `id` on the bridge: `approve`, `reject`, `reject <why>`, or
    /// `try again` for one that is approved and did not reach the World.
    pub fn answer(&self, id: ProposalId, said: &str) -> Result<Decided, Wrong> {
        let said = said.trim();
        let (verb, words) = said.split_once([' ', ':']).unwrap_or((said, ""));
        self.decide(id, verb, words)
    }

    /// Records the sovereign's decision: `verb` and what was said after it. That is quick;
    /// [`Scribe::end`] does what follows from it.
    pub fn decide(&self, id: ProposalId, verb: &str, words: &str) -> Result<Decided, Wrong> {
        if !self.db.exists() {
            return Err(Phrase::of(|l| l.scribe.nothing_proposed).into());
        }
        match (verb, words.trim_start_matches(':').trim()) {
            ("approve", "") | ("try", "again") => self.approve(id),
            ("approve", _) => Err(Phrase::of(|l| l.scribe.approve_bare).into()),
            ("reject", why) => self.reject(id, Some(why).filter(|w| !w.is_empty())),
            _ => Err(Phrase::of(|l| l.scribe.say_which).into()),
        }
    }

    /// An approval, or another try for an approved one that did not get into the World.
    pub fn approve(&self, id: ProposalId) -> Result<Decided, Wrong> {
        let ledger = Ledger::open(self.db).map_err(text)?;
        let p = ledger.proposal(id).map_err(text)?;
        match &p.decision {
            Some(_) if p.unfinished() => {}
            Some(d) => return Err(already(id, d.verdict)),
            None if p.baseless() => {
                return Err(Phrase::of(|l| l.scribe.too_old(&id, &p.target)).into());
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

    fn reject(&self, id: ProposalId, reason: Option<&str>) -> Result<Decided, Wrong> {
        let ledger = Ledger::open(self.db).map_err(text)?;
        let p = ledger.proposal(id).map_err(text)?;
        if let Some(d) = p.decision {
            return Err(already(id, d.verdict));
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
    fn hold(&self, id: ProposalId) -> Result<Hold, Wrong> {
        Hold::take(self.db, &id)
            .map_err(|e| Wrong::from(e).with(|_, why| format!("{id}: {why}")))?
            .map_err(|who| Phrase::of(|l| l.scribe.being_written(&id, &who)).into())
    }

    /// Carries out what was decided: an approved change is written into the World, and the logbook
    /// is told how that went. This takes as long as the hooks of the World's git do.
    pub fn end(&self, decided: Decided) -> Came {
        if decided.verdict == Verdict::Approved {
            return self.carry_out(&mut self.engine()?, decided.id);
        }
        Ok(decided.stands())
    }

    /// Takes up what an earlier process left between a decision and its end. Says how each went.
    pub fn finish(&self) -> Vec<Came> {
        if let Err(e) = self.finish_goals() {
            return vec![Err(e)];
        }
        let mut told = self.finish_proposals();
        told.extend(self.finish_picks());
        told
    }

    fn finish_proposals(&self) -> Vec<Came> {
        let left = || -> Result<Vec<ProposalId>, Wrong> {
            let Some(ledger) = Ledger::open_existing(self.db).map_err(text)? else {
                return Ok(Vec::new());
            };
            let mut left = Vec::new();
            for p in ledger.proposals().map_err(text)? {
                let own = p.decision.is_none() && self.is_ordered(&ledger, &p)?;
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

    /// The sovereign has already said that `p`, which nobody decided yet, is to be: they set a goal,
    /// or picked a rule.
    fn is_ordered(&self, ledger: &Ledger, p: &Proposal) -> Result<bool, Wrong> {
        Ok(match p.author {
            ProposalAuthor::Human => true,
            ProposalAuthor::Captain => is_picked(&ledger.execution(p.execution).map_err(text)?),
            ProposalAuthor::Crew => false,
        })
    }

    fn finish_one(&self, engine: &mut Engine, id: ProposalId) -> Result<Option<Phrase>, Wrong> {
        // somebody is at it now, and it is theirs to end
        if held(self.db, &id).is_some() {
            return Ok(None);
        }
        let _hold = self.hold(id)?;
        let p = engine.ledger.proposal(id).map_err(text)?;
        if p.decision.is_none() {
            match p.author {
                ProposalAuthor::Human => self.captain_approves(&engine.ledger, id)?,
                _ => self.approve_picked(&engine.ledger, id)?,
            }
        } else if !p.unfinished() {
            return self.tell(engine, id).map(|()| None);
        }
        let came = self.carry_out(engine, id);
        // the card it was picked on says how it went, though the process that heard the pick is gone
        let e = engine.ledger.execution(p.execution).map_err(text)?;
        if let Some(offer) = picked_on(&e) {
            let card = engine.ledger.act_offer(offer).map_err(text)?;
            if card.choice.is_some_and(|c| c.came.is_none()) {
                engine
                    .ledger
                    .act_came(offer, &came.clone().map_err(Phrase::from))
                    .map_err(text)?;
            }
        }
        came.map(Some)
    }

    // ── goals ───────────────────────────────────────────────────────────────────

    /// `/goal`: the sovereign's words become a Goal that serves the Vision.
    pub fn goal(&self, words: &str) -> Came {
        let order = GoalOrder::parse(words)?;
        self.own(SET, |bundle| goal(bundle, &order))
    }

    /// `/goal done`, `/goal drop` and `/goal reopen`: where a goal stands now (Goals.tla). The
    /// page stays, and git keeps what it said before.
    pub fn step(&self, id: &str, step: GoalStep) -> Came {
        self.own(because(step), |bundle| {
            if let Some(why) = no_step(bundle, id, step) {
                return Err(why.into());
            }
            let page = ConceptId::new(id).map_err(text)?;
            let after = canon::goal_in_state(bundle, &page, step.state())
                .ok_or_else(|| Phrase::of(|l| l.scribe.odd_header(&id)))?;
            Ok(json!({ "op": "update", "id": id, "text": after }))
        })
    }

    // ── rules ───────────────────────────────────────────────────────────────────

    /// The sovereign picked the rule on the card `offer`: its page is written by the host, from what
    /// the card showed, and their pick approves and verifies it. Nothing but that pick, which is on
    /// record before this is called, makes a rule.
    pub fn keep(&self, offer: OfferId) -> Came {
        let engine = self.engine()?;
        let card = engine.ledger.act_offer(offer).map_err(text)?;
        let rule = card.chosen().and_then(|o| o.keeps.as_ref());
        let rule = rule.ok_or_else(|| Phrase::of(|l| l.scribe.no_rule_picked(&offer)))?;
        let cleared = match &rule.replaces {
            Some((old, _)) => self.clear(old, true, None)?,
            None => Cleared::default(),
        };
        let rules = self.rules()?;
        let came = self.pick(self.engine()?, &format!("{PICKED}{offer}."), |bundle| {
            kept(bundle, &rules, rule)
        });
        cleared.told(came)
    }

    /// The sovereign drops a rule, on a card or with `/forget`. Its page stays.
    pub fn forget(&self, id: &str) -> Came {
        self.drop_rule(id, None)
    }

    /// `mark`: of the pick about its page, if it was one.
    fn drop_rule(&self, id: &str, mark: Option<&str>) -> Came {
        let rules = self.rules()?;
        let Some(rule) = rules.get(id) else {
            return Err(Phrase::of(|l| l.scribe.no_rule(&id)).into());
        };
        // a page that still says the rule is retired as it stands, with all that is written under it
        let world = Bundle::load(self.world).map_err(text)?;
        let live = |c: &canon::Concept| c.status != Some(canon::Status::Deprecated);
        let page = world.read(id).filter(|c| live(c));
        let says = page.is_some_and(|c| c.way.as_ref() == Some(&rule.way));
        let cleared = self.clear(id, !says, mark)?;
        let came = self.pick(self.engine()?, FORGOTTEN, |bundle| {
            let up = purpose(bundle)?;
            Ok(json!({ "op": "deprecate", "id": id, "supersededBy": up.as_str() }))
        });
        cleared.told(came)
    }

    /// The rules of this World, by the ledger.
    fn rules(&self) -> Result<Rules, Wrong> {
        let ledger = Ledger::open(self.db).map_err(text)?;
        let world = Bundle::load(self.world).map_err(text)?;
        Rules::read(ledger.reading(), &world).map_err(text)
    }

    /// Makes room on the page `id` for what the sovereign picked about it. What somebody wrote there
    /// and did not commit goes into git first, as it was found (Canon.tla `KeepFound`). `restore`:
    /// then the page of a rule they keep reads again as they decided it.
    fn clear(&self, id: &str, restore: bool, mark: Option<&str>) -> Result<Cleared, Wrong> {
        let mut canon = Canon::open(self.world).map_err(text)?;
        let _pen = canon.pen(self.patience).map_err(text)?;
        let page = ConceptId::new(id).map_err(text)?;
        let waiting = Ledger::open(self.db).and_then(|l| waiting(l.reading()));
        let waiting = waiting.map_err(text)?;
        if waiting.iter().any(|p| p.unfinished() && p.target == id) {
            return Err(Phrase::of(|l| l.scribe.try_that_first(&id)).into());
        }
        let mut cleared = Cleared {
            found: canon.keep_found(&page).map_err(text)?.is_some(),
            restored: false,
        };
        let rules = self.rules()?;
        let other = rules.get(id).filter(|r| r.page != Stands::AsDecided);
        if let Some(rule) = other.filter(|_| restore) {
            let record = rule.decided.to_string();
            canon
                .put_right(&page, &rule.text, &rule.at, &record, mark)
                .map_err(text)?;
            cleared.restored = true;
        }
        Ok(cleared)
    }

    /// Carries out what the sovereign picked about a page that says something else than they decided,
    /// or a rule that nobody picked here. It has to be the page they were shown.
    pub fn settle_page(&self, picked: &PickedPage) -> Came {
        let id = picked.seen.page.as_str();
        let rules = self.rules()?;
        let held = rules.get(id);
        let now = match held {
            Some(rule) => Some(rule.seen()),
            None => (rules.loose.iter())
                .find(|l| l.id.as_str() == id)
                .map(|l| l.seen()),
        };
        if now.as_ref() != Some(&picked.seen) {
            return Err(changed(id));
        }
        let mark = mark_of(picked);
        match &picked.pick {
            RulePick::Leave => Ok(Phrase::default()),
            RulePick::Restore => {
                let cleared = self.clear(id, true, Some(&mark))?;
                // a page that was only taken away takes no commit
                let canon = Canon::open(self.world).map_err(text)?;
                let (to, but) = match cleared.restored {
                    true => (committed_to(&canon), adrift(&canon)),
                    false => (Phrase::default(), None),
                };
                let told = self.tell_restored(picked);
                let reply = Phrase::with(|lang| lang.scribe.restored(&to.is(lang)));
                said(cleared.told(Ok(and(reply, but))), told)
            }
            RulePick::Drop => self.drop_rule(id, Some(&mark)),
            RulePick::Hold(words) => {
                let cleared = self.clear(id, false, None)?;
                let rules = self.rules()?;
                let opening = format!("{PICKED}{}.", picked.id);
                let came = self.pick(self.engine()?, &opening, |bundle| {
                    taken(bundle, &rules, &picked.seen, words)
                });
                cleared.told(came)
            }
        }
    }

    /// Writes into the logbook that the page was put back at the pick `picked`: then that pick is
    /// carried out, and the same words on the page another day are asked about again.
    fn tell_restored(&self, picked: &PickedPage) -> Result<(), Wrong> {
        let (id, by) = (&picked.seen.page, picked.seen.decided);
        let by = by.ok_or_else(|| Phrase::of(|l| l.scribe.nobody_decided))?;
        let line = json!({
            "kind": "decision",
            "text": format!("The page {id} reads again as the sovereign decided it in {by}, by their pick on {}.", picked.id),
            "cites": [by.to_string()],
        });
        let code = format!(
            "{RESTORED}{}.\nreturn await log.write({line});\n",
            picked.id
        );
        self.operate(&mut self.engine()?, "log.write", code)
            .map(|_| ())
    }

    /// What the sovereign picked on a card, and about a page of a rule, that an earlier process wrote
    /// down and did not begin (Canon.tla `Pick`), or did not tell the end of.
    fn finish_picks(&self) -> Vec<Came> {
        let read = || -> Result<_, Wrong> {
            let Some(ledger) = Ledger::open_existing(self.db).map_err(text)? else {
                return Ok(Default::default());
            };
            let cards = ledger.acts_without_end().map_err(text)?;
            Ok((cards, ledger.rule_picks().map_err(text)?))
        };
        let (cards, picks) = match read() {
            Ok(left) => left,
            Err(e) => return vec![Err(e)],
        };
        let mut told = Vec::new();
        for card in cards {
            let Some(chosen) = card.chosen() else {
                continue;
            };
            let forgets = chosen.line.strip_prefix("/forget ");
            if chosen.keeps.is_none() && forgets.is_none() {
                continue;
            }
            // somebody is at it now, and it is theirs to end
            let Ok(Ok(_hold)) = Hold::try_take(self.db, &card.id) else {
                continue;
            };
            let came = match forgets {
                Some(id) => self.forgotten(id),
                None => self.kept_on(card.id),
            };
            let ledger = Ledger::open(self.db).map_err(text);
            // it may have come to its end while this waited
            let open = |l: &Ledger| {
                l.act_offer(card.id)
                    .is_ok_and(|c| c.choice.is_some_and(|c| c.came.is_none()))
            };
            match ledger {
                Ok(l) if open(&l) => {
                    let came = came.map_err(Phrase::from);
                    told.extend(l.act_came(card.id, &came).map_err(text).err().map(Err))
                }
                Ok(_) => {}
                Err(e) => told.push(Err(e)),
            }
        }
        // of what was picked about one page, the last counts
        let last: BTreeMap<&str, &PickedPage> =
            picks.iter().map(|p| (p.seen.page.as_str(), p)).collect();
        for picked in last.into_values() {
            let Ok(Ok(_hold)) = Hold::try_take(self.db, &picked.id) else {
                continue;
            };
            told.extend(self.settle_again(picked).transpose());
        }
        told
    }

    /// `None`: nothing is left to do about `picked`.
    fn settle_again(&self, picked: &PickedPage) -> Result<Option<Phrase>, Wrong> {
        if picked.pick == RulePick::Leave {
            return Ok(None);
        }
        let rules = self.rules()?;
        let held = rules.get(&picked.seen.page);
        let loose = rules.loose.iter().map(|l| l.seen());
        let as_seen = match held {
            Some(rule) => rule.page != Stands::AsDecided && rule.seen() == picked.seen,
            None => loose.into_iter().any(|seen| seen == picked.seen),
        };
        let ledger = Ledger::open(self.db).map_err(text)?;
        for opening in [PICKED, RESTORED] {
            let opening = format!("{opening}{}.", picked.id);
            if ledger
                .begun_with(OPERATOR, &opening)
                .map_err(text)?
                .is_some()
            {
                return Ok(None);
            }
        }
        // the crash came after the page was put right, and before what follows from that
        let mark = mark_of(picked);
        let put_right = || {
            let canon = Canon::open(self.world).map_err(text)?;
            Ok::<_, Wrong>(canon.inscribed(&mark).map_err(text)?.is_some())
        };
        match picked.pick {
            RulePick::Restore if put_right()? => self.tell_restored(picked).map(|()| None),
            RulePick::Drop if held.map(|h| h.decided) == picked.seen.decided && put_right()? => {
                self.drop_rule(&picked.seen.page, Some(&mark)).map(Some)
            }
            _ if as_seen => self.settle_page(picked).map(Some),
            _ => Ok(None),
        }
    }

    /// The rule picked on `offer`: written now, or what came of it when that was begun.
    fn kept_on(&self, offer: OfferId) -> Came {
        let mut engine = self.engine()?;
        let opening = format!("{PICKED}{offer}.");
        let begun = engine.ledger.begun_with(OPERATOR, &opening).map_err(text)?;
        let Some(begun) = begun else {
            return self.keep(offer);
        };
        let all = engine.ledger.proposals().map_err(text)?;
        match all.into_iter().find(|p| p.execution == begun) {
            Some(p) => {
                let _hold = self.hold(p.id)?;
                self.carry_out(&mut engine, p.id)
            }
            None => Err(Phrase::of(|l| l.scribe.not_written_down).into()),
        }
    }

    fn forgotten(&self, id: &str) -> Came {
        match self.rules()?.get(id) {
            Some(_) => self.forget(id),
            None => Ok(Phrase::of(|l| l.scribe.dropped(&""))),
        }
    }

    /// A change to the rules that the sovereign picked. Theseus is its author, so their pick is an
    /// approval of somebody else's page and may verify it.
    fn pick(
        &self,
        engine: Engine,
        opening: &str,
        change: impl FnOnce(&Bundle) -> Result<Value, Wrong>,
    ) -> Came {
        self.settle(engine, ProposalAuthor::Captain, opening, change)
    }

    /// A change to the goals in the sovereign's own name.
    pub(crate) fn own(
        &self,
        why: &str,
        change: impl FnOnce(&Bundle) -> Result<Value, Wrong>,
    ) -> Came {
        let opening = format!("// {why}");
        self.settle(self.engine()?, ProposalAuthor::Human, &opening, change)
    }

    /// Proposes `change` as `author`, approves it and carries it out, all at the sovereign's one
    /// act. `opening`: how its script begins, and why it is made.
    fn settle(
        &self,
        mut engine: Engine,
        author: ProposalAuthor,
        opening: &str,
        change: impl FnOnce(&Bundle) -> Result<Value, Wrong>,
    ) -> Came {
        let canon = engine
            .canon
            .clone()
            .ok_or_else(|| Phrase::of(|l| l.scribe.no_world(&self.world.display())))?;
        let change = change(canon.bundle())?;
        let because = Value::from(opening.trim_start_matches("// "));
        engine.author = author;
        let code = format!("{opening}\nreturn await canon.propose({change}, {because});\n");
        let id = match self.operate(&mut engine, "canon.propose", code)? {
            Value::String(id) => parse_id(&id)?,
            other => return Err(format!("canon.propose returned {other}, not a proposal").into()),
        };
        let _hold = self.hold(id)?;
        match author {
            ProposalAuthor::Human => self.captain_approves(&engine.ledger, id)?,
            _ => self.approve_picked(&engine.ledger, id)?,
        }
        self.carry_out(&mut engine, id)
    }

    fn approve_picked(&self, ledger: &Ledger, id: ProposalId) -> Result<(), Wrong> {
        self.approve_as(Decider::Human, ledger, id)
    }

    /// Goals and rules a crash cut off before they were proposed go on, still at the sovereign's
    /// word. One that a living process works on is left to it.
    fn finish_goals(&self) -> Result<(), Wrong> {
        let Some(ledger) = Ledger::open_existing(self.db).map_err(text)? else {
            return Ok(());
        };
        for id in ledger.resumable().map_err(text)? {
            let e = ledger.execution(id).map_err(text)?;
            if !is_own(&e) || held(self.db, &id).is_some() {
                continue;
            }
            let mut engine = self.engine()?;
            engine.author = match is_picked(&e) {
                true => ProposalAuthor::Captain,
                false => ProposalAuthor::Human,
            };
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
    ) -> Result<Value, Wrong> {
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
            RunOutcome::Failed { error, .. } => Err(error.message.into()),
            other => Err(format!("{id} did not end: {other:?}").into()),
        }
    }

    fn captain_approves(&self, ledger: &Ledger, id: ProposalId) -> Result<(), Wrong> {
        self.approve_as(Decider::Captain, ledger, id)
    }

    fn approve_as(&self, by: Decider, ledger: &Ledger, id: ProposalId) -> Result<(), Wrong> {
        let decided = ledger.decide_proposal(id, Verdict::Approved, by, None);
        if let Err(e) = decided {
            // someone else may just have taken it up; then it only has to be carried out
            let p = ledger.proposal(id).map_err(text)?;
            return match p.decision {
                Some(d) if d.verdict == Verdict::Approved => Ok(()),
                _ => Err(e.into()),
            };
        }
        self.emit("Approve", id);
        Ok(())
    }

    // ── inscription ─────────────────────────────────────────────────────────────

    /// Inscribes an approved proposal, tells the logbook, and says how it went.
    fn carry_out(&self, engine: &mut Engine, id: ProposalId) -> Came {
        let mut canon = Canon::open(self.world).map_err(text)?;
        let (end, _pen) = match canon.pen(self.patience) {
            Ok(pen) => (self.inscribe(&engine.ledger, &mut canon, id)?, Some(pen)),
            Err(e) => (End::Failed(Phrase::with(|lang| e.said(lang))), None),
        };
        let p = engine.ledger.proposal(id).map_err(text)?;
        // another process may have ended it while this one waited for the pen
        if let End::Failed(why) | End::Halted(why) = &end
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
        let altered = altered(&engine.ledger, &canon, id);
        let adrift = adrift(&canon).filter(|_| matches!(end, End::Applied));
        let but = altered.into_iter().chain(adrift);
        let page = &p.target;
        let rules = Rules::read(engine.ledger.reading(), canon.bundle()).map_err(text)?;
        let about_a_rule = is_picked(&engine.ledger.execution(p.execution).map_err(text)?);
        let reply = match end {
            // by what they decided, whatever a hook made of the page
            End::Applied if about_a_rule => {
                let to = committed_to(&canon);
                let held = rules.get(page).is_some();
                let came = Phrase::with(|lang| match held {
                    true => lang.scribe.kept(&to.is(lang)),
                    false => lang.scribe.dropped(&to.is(lang)),
                });
                Ok(and(came, but))
            }
            End::Applied => {
                let step = own.then(|| step_of(&p));
                let came = Phrase::of(|l| match step {
                    None => l.scribe.applied(page),
                    Some(None) => l.scribe.goal_set(page),
                    Some(Some(GoalStep::Reach)) => l.scribe.goal_reached(page),
                    Some(Some(GoalStep::Drop)) => l.scribe.goal_dropped(page),
                    Some(Some(GoalStep::Reopen)) => l.scribe.goal_reopened(page),
                });
                Ok(and(came, but))
            }
            End::Refused(why) => {
                Err(Phrase::with(|lang| lang.scribe.refused(page, &why.is(lang))).into())
            }
            End::Halted(why) => {
                Err(Phrase::with(|lang| lang.scribe.halted(page, &why.is(lang))).into())
            }
            End::Failed(why) => {
                Err(Phrase::with(|lang| lang.scribe.failed(page, &why.is(lang))).into())
            }
        };
        said(reply, told)
    }

    /// Canon.tla from `TakePen` to `Record` or `Refuse`. The caller holds the pen.
    fn inscribe(&self, ledger: &Ledger, canon: &mut Canon, id: ProposalId) -> Result<End, Wrong> {
        if let Err(e) = mend(ledger, canon) {
            return Ok(End::Failed(e.why));
        }
        let p = ledger.proposal(id).map_err(text)?;
        match &p.inscription {
            Some((Inscription::Applied { .. }, _)) => return Ok(End::Applied),
            Some((Inscription::Refused(why), _)) => return Ok(End::Refused(why.clone())),
            _ => {}
        }
        let decision = p.decision.as_ref();
        let decision = decision.ok_or_else(|| Phrase::of(|l| l.scribe.not_decided))?;
        let begin = |files: &[(ConceptId, String)]| {
            let files = files
                .iter()
                .map(|(file, text)| (file.to_string(), content_hash(text.as_bytes())))
                .collect();
            ledger
                .record_inscription(id, &Inscription::Begun(files))
                .map_err(|e| Stop::Ledger(e.into()))
        };
        // the change is in git: what else is due on it, then the record
        let record = |canon: &mut Canon, commit: String| {
            self.emit("Inscribe", id);
            match self.vouch(canon, &p, |files| {
                begin(files)?;
                self.emit("WriteVouch", id);
                Ok(())
            }) {
                Ok(()) => {}
                Err(Stop::Ledger(e)) => return Err(e),
                Err(Stop::Canon(e)) => {
                    return Ok(End::Failed(Phrase::with(|lang| {
                        lang.scribe.still_draft(&e.said(lang))
                    })));
                }
            }
            let applied = Inscription::Applied {
                commit: commit.clone(),
            };
            ledger.record_inscription(id, &applied).map_err(text)?;
            self.emit("Record", id);
            Ok(End::Applied)
        };
        match canon.inscribed(&decision.mark) {
            Ok(Some(commit)) => return record(canon, commit),
            Ok(None) => {}
            Err(e) => return Ok(e.into()),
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
        let picks = [(kept, whole(&tree, &p)?)];
        let written = canon.inscribe_all(&picks, Some(&decision.mark), |files| {
            for (file, _) in files {
                tree.require_clean(file)?;
            }
            begin(files)?;
            self.emit("Write", id);
            Ok(())
        });
        let stopped = match written {
            Ok(commit) => return record(canon, commit),
            Err(Stop::Ledger(e)) => return Err(e),
            Err(Stop::Canon(e)) => e,
        };
        // a git that outlived a crash may have finished the commit just now
        if let Ok(Some(commit)) = canon.inscribed(&decision.mark) {
            return record(canon, commit);
        }
        let why = Phrase::with(|lang| stopped.said(lang));
        let refused = canon
            .proposal(kept)
            .is_some_and(|p| matches!(p.state, ProposalState::Rejected(_)));
        if !refused {
            return Ok(stopped.into());
        }
        let refusal = Inscription::Refused(why.clone());
        ledger.record_inscription(id, &refusal).map_err(text)?;
        self.emit("Refuse", id);
        Ok(End::Refused(why))
    }

    /// The sovereign approved `p` as it was shown to them; if it says what they want, that verifies
    /// it too. Nothing is due any more when the commit had the verification in it ([`whole`]).
    fn vouch(
        &self,
        canon: &mut Canon,
        p: &Proposal,
        begin: impl FnOnce(&[(ConceptId, String)]) -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        let change = change(p).map_err(Stop::Ledger)?;
        if !theirs(p) || matches!(change, Change::Deprecate { .. }) {
            return Ok(());
        }
        let owner = Verifier::Human(OWNER.into());
        if canon
            .vouch(change.target(), owner, &change.after(""), begin)?
            .is_some()
        {
            self.emit("Vouch", p.id);
        }
        Ok(())
    }

    // ── logbook ─────────────────────────────────────────────────────────────────

    /// The logbook has not heard where `p` stands.
    fn untold(&self, ledger: &Ledger, p: &Proposal) -> Result<bool, Wrong> {
        let Some(at) = p.settled_at() else {
            return Ok(false);
        };
        let mut told = ledger.told_of(p.id, OPERATOR).map_err(text)?;
        if told.is_none() && !p.approved() {
            // a rejection is all there is to tell, and the captain's own line has it
            told = ledger.told_of(p.id, CAPTAIN).map_err(text)?;
        }
        Ok(told.is_none_or(|told| told.as_str() < at))
    }

    /// Writes where `id` stands into the logbook, once. The words that are somebody's own (the
    /// reason, the path) are filled in from the record it cites.
    fn tell(&self, engine: &mut Engine, id: ProposalId) -> Result<(), Wrong> {
        let p = engine.ledger.proposal(id).map_err(text)?;
        let Some(decision) = p
            .decision
            .as_ref()
            .filter(|_| matches!(self.untold(&engine.ledger, &p), Ok(true)))
        else {
            return Ok(());
        };
        let what = format!("{id}, to {} {{{id}.target}}", p.op());
        let head = match (decision.verdict, p.author) {
            // from before the ledger wrote the captain's line itself
            (Verdict::Rejected, _) => format!("The sovereign rejected {what}"),
            (_, ProposalAuthor::Human) => {
                let did = match step_of(&p) {
                    None => "set",
                    Some(GoalStep::Reach) => "said is reached",
                    Some(GoalStep::Drop) => "dropped",
                    Some(GoalStep::Reopen) => "took up again",
                };
                format!("The goal the sovereign {did}, {{{id}.target}},")
            }
            _ => format!("{what},"),
        };
        let tail = match (&p.inscription, &decision.reason) {
            (Some((Inscription::Applied { commit }, _)), _) => {
                let canon = Canon::open(self.world).ok();
                let but = canon.and_then(|c| altered(&engine.ledger, &c, id));
                // braces would be read as a place to fill in
                let but = but.map(|b| format!(" {}.", b.en().replace(['{', '}'], "?")));
                let but = but.unwrap_or_default();
                format!(" is in the World: commit {}.{but}", short(commit))
            }
            (Some((Inscription::Refused(_), _)), _) => {
                format!(" was not applied: {{{id}.error}}.")
            }
            (Some((Inscription::Failed(_), _)), _) => {
                format!(" is not in the World yet: {{{id}.error}}.")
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
fn said(reply: Came, told: Result<(), Wrong>) -> Came {
    let Err(e) = told else { return reply };
    let missing = |lang: Lang, said: &str| lang.scribe.not_in_logbook(&said, &e.why.is(lang));
    match reply {
        Ok(said) => Ok(Phrase::with(|lang| missing(lang, said.is(lang)))),
        Err(wrong) => Err(wrong.with(missing)),
    }
}

/// `reply`, and what else has to be said, each a sentence of its own.
fn and(reply: Phrase, but: impl IntoIterator<Item = Phrase>) -> Phrase {
    let all: Vec<Phrase> = std::iter::once(reply).chain(but).collect();
    joined(&all, ". ")
}

fn already(id: ProposalId, verdict: Verdict) -> Wrong {
    Phrase::of(|l| match verdict {
        Verdict::Approved => l.records.approved(&id),
        Verdict::Rejected => l.records.rejected(&id),
    })
    .into()
}

/// Whether `e` is a goal the sovereign set, or a rule they picked. Its script carries their words, so nobody but
/// [`Scribe::finish`] takes it up.
pub fn is_own(e: &Execution) -> bool {
    let first = e.code.lines().next().and_then(|l| l.strip_prefix("// "));
    let goal =
        first.is_some_and(|why| why == SET || GoalStep::ALL.iter().any(|s| why == because(*s)));
    e.role == OPERATOR && goal || is_picked(e)
}

/// Whether `e` writes a rule that the sovereign picked, or drops one.
fn is_picked(e: &Execution) -> bool {
    e.role == OPERATOR && [PICKED, FORGOTTEN].iter().any(|by| e.code.starts_with(by))
}

/// The card whose pick `e` carries out.
fn picked_on(e: &Execution) -> Option<OfferId> {
    let rest = e.code.strip_prefix(PICKED)?.strip_prefix("offer/")?;
    rest.split_once('.')?.0.parse().ok().map(OfferId)
}

/// Puts back every file a crash left written without its commit: one that reads exactly as an
/// unfinished inscription said it would, and that git does not have so. Anything else on disk is
/// somebody's own. The caller holds the pen.
fn mend(ledger: &Ledger, canon: &Canon) -> Result<(), Wrong> {
    for p in ledger.proposals().map_err(text)? {
        if !p.unfinished() {
            continue;
        }
        for (file, hash) in ledger.begun(p.id).map_err(text)?.into_iter().flatten() {
            let id = ConceptId::new(&file).map_err(text)?;
            let ours = files::read(canon.bundle().root().join(&file))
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
pub fn altered(ledger: &Ledger, canon: &Canon, id: ProposalId) -> Option<Phrase> {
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
        Ok::<_, Wrong>(is(&has) || is(&has.replace("\r\n", "\n")))
    };
    let files: Vec<&str> = (meant.iter())
        .filter(|(file, hashes)| same(file, hashes) != Ok(true))
        .map(|(file, _)| file.as_str())
        .collect();
    (!files.is_empty()).then(|| {
        Phrase::with(|lang| {
            let t = &lang.scribe;
            t.altered(&match &files[..] {
                [most @ .., last] if !most.is_empty() => t.and(&most.join(", "), last),
                all => all.concat(),
            })
        })
    })
}

/// The sovereign approved `p` themselves.
fn theirs(p: &Proposal) -> bool {
    p.decision.as_ref().is_some_and(|d| d.by == Decider::Human)
}

/// Their verification of `p`, to go in with its content: only where nothing can change that on the
/// way, or their name would stand under what they were not shown (Canon.tla `Commit`).
fn whole(canon: &Canon, p: &Proposal) -> Result<Option<Vouch>, Wrong> {
    let Some(decision) = p.decision.as_ref().filter(|_| theirs(p)) else {
        return Ok(None);
    };
    let page = ConceptId::new(&p.target).map_err(text)?;
    if canon.may_change(&page).map_err(text)? {
        return Ok(None);
    }
    let at = decision.at.get(..19).unwrap_or(&decision.at);
    Ok(Some(Vouch {
        by: Verifier::Human(OWNER.into()),
        at: format!("{at}Z"),
    }))
}

fn change(p: &Proposal) -> Result<Change, Wrong> {
    Ok(Change::from_fields(|name| p.change[name].as_str())?)
}

/// Where a commit went, for whoever keeps their history themselves.
fn committed_to(world: &Canon) -> Phrase {
    if canon::own_repository(world.bundle().root()) {
        return Phrase::default();
    }
    let branch = world.branch();
    Phrase::of(|l| match &branch {
        Some(branch) => l.scribe.to_branch(branch),
        None => l.scribe.to_none.into(),
    })
}

/// What to do about a commit that no branch has: git shows it nowhere once something else is checked
/// out.
fn adrift(world: &Canon) -> Option<Phrase> {
    let kept = canon::own_repository(world.bundle().root()) || world.branch().is_some();
    (!kept).then(|| Phrase::of(|l| l.scribe.adrift))
}

fn short(commit: &str) -> &str {
    commit.get(..10).unwrap_or(commit)
}

/// The page that says what the project is for.
fn purpose(bundle: &Bundle) -> Result<&ConceptId, Wrong> {
    let world = bundle.concepts().find(|c| c.is_type("World"));
    let top = world.or_else(|| bundle.concepts().find(|c| c.is_vision()));
    let top = top.ok_or_else(|| Phrase::of(|l| l.scribe.no_purpose))?;
    Ok(&top.id)
}

/// The change that writes `rule` down: a page of its own, or a new text on the page of the one it
/// takes the place of. What they approved under that one stays under it.
fn kept(bundle: &Bundle, rules: &Rules, rule: &KeptRule) -> Result<Value, Wrong> {
    let way = Way {
        said: rule.said.clone(),
        means: rule.means.clone(),
        when: rule.when.clone(),
        said_in: Some(rule.said_in.to_string()),
    };
    let (op, id, besides) = match &rule.replaces {
        Some((id, read)) => {
            let old = rules.get(id).filter(|r| r.text == *read);
            let old = old.ok_or_else(|| Phrase::of(|l| l.scribe.old_changed))?;
            ("update", old.id.clone(), old.besides.as_str())
        }
        None => ("create", rules.next(bundle), ""),
    };
    written(bundle, rules, op, &id, &way, besides)
}

/// The change that makes a rule of `words`, which the page `seen` says and the sovereign picked. What
/// else it says was on the card too, and stays.
fn taken(bundle: &Bundle, rules: &Rules, seen: &Seen, words: &RuleWords) -> Result<Value, Wrong> {
    let id = seen.page.as_str();
    let held = rules.get(id);
    let loose = rules.loose.iter().find(|l| l.id.as_str() == id);
    let (now, says, besides) = match (held, loose) {
        (Some(h), _) => match &h.page {
            Stands::Otherwise(says) => (h.seen(), says.as_ref(), &h.besides),
            _ => (h.seen(), None, &h.besides),
        },
        (None, Some(l)) => (l.seen(), Some(&l.way), &l.besides),
        (None, None) => return Err(Phrase::of(|l| l.scribe.no_rule_now(&id)).into()),
    };
    let same = |w: &&Way| (&w.said, &w.means, &w.when) == (&words.said, &words.means, &words.when);
    if now != *seen || says.filter(same).is_none() {
        return Err(changed(id));
    }
    let way = Way {
        said: words.said.clone(),
        means: words.means.clone(),
        when: words.when.clone(),
        // the talk it names is one of another ledger, or of nobody's
        said_in: None,
    };
    let id = ConceptId::new(id).map_err(text)?;
    written(bundle, rules, "update", &id, &way, besides)
}

/// What marks the commit that put a page right at `picked`. Another ledger of the same project, a
/// colleague's or one that was lost, has picks of the same number.
fn mark_of(picked: &PickedPage) -> String {
    format!("{} {}", picked.id, picked.at)
}

fn changed(page: &str) -> Wrong {
    Phrase::of(|l| l.scribe.changed(&page)).into()
}

fn written(
    bundle: &Bundle,
    rules: &Rules,
    op: &str,
    id: &ConceptId,
    way: &Way,
    besides: &str,
) -> Result<Value, Wrong> {
    rules.room(id, way).map_err(text)?;
    let at = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let mut page = way.page(id, purpose(bundle)?, &at);
    if !besides.is_empty() {
        let _ = writeln!(page, "\n{besides}");
    }
    Ok(json!({ "op": op, "id": id.as_str(), "text": page }))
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
pub fn no_step(bundle: &Bundle, id: &str, step: GoalStep) -> Option<Phrase> {
    let Some(goal) = bundle.read(id) else {
        return Some(Phrase::of(|l| l.records.missing(&id)));
    };
    if !goal.is_type("Goal") || goal.is_vision() {
        return Some(Phrase::of(|l| l.scribe.not_a_goal(&id)));
    }
    let state = goal.state.as_deref();
    let retired = goal.status == Some(canon::Status::Deprecated);
    match step {
        GoalStep::Reopen if retired => Some(Phrase::of(|l| l.scribe.dropped_for_good).into()),
        GoalStep::Reopen if !goal.is_over() => Some(Phrase::of(|l| l.scribe.under_way).into()),
        GoalStep::Reach | GoalStep::Drop if state == Some("done") => {
            Some(Phrase::of(|l| l.scribe.reached).into())
        }
        GoalStep::Reach | GoalStep::Drop if goal.is_over() => {
            Some(Phrase::of(|l| l.scribe.is_dropped).into())
        }
        _ => None,
    }
}

/// The creation of the Goal `order` says: under way, and serving the Vision.
fn goal(bundle: &Bundle, order: &GoalOrder) -> Result<Value, Wrong> {
    let words = &order.words;
    let serves = purpose(bundle)?;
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
    let mut body = canon::prose(words);
    if let Some(when) = &order.done_when {
        let _ = writeln!(more, "  measures:\n    - {}", Value::from(when.as_str()));
        let _ = write!(body, "\n\nDone when: {}", canon::prose(when));
    }
    let page = format!(
        "---\ntype: Goal\ntitle: {}\nstatus: draft\ngenerated: {{by: \"human:owner\", at: \"{at}\"}}\ntheseus:\n  horizon: {horizon}\n  state: active\n{more}  relations:\n    - {{rel: serves, to: {}}}\n---\n\n{body}\n",
        Value::from(words.as_str()),
        Value::from(serves.relative_from(&id)),
    );
    Ok(json!({ "op": "create", "id": path, "text": page }))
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
        let whose = "what the project is for, or how its work is done: only the sovereign approves it (charter article 1)";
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
        out.push(("stopped", why.en().to_owned()));
    }
    out
}

/// The change as lines to read: `+` comes, `-` goes.
pub fn diff(p: &Proposal) -> Result<String, Wrong> {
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
/// Theseus wrote: it has the proposals, and no decisions. After them the pages that say a rule the
/// sovereign did not decide: the bridge asks about each.
pub fn list(db: &Path, world: &Path) -> Result<String, Wrong> {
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
                let _ = writeln!(
                    out,
                    "    approved, not in the World yet: {}",
                    inline(why.en())
                );
            }
            _ if p.unfinished() => out.push_str("    approved, not in the World yet\n"),
            _ => {}
        }
    }
    if out.is_empty() {
        out.push_str("no changes to the World are waiting for you\n");
    } else {
        out.push_str("\ntheseus why proposal/N shows one with its diff; theseus approve or theseus reject decides it\n");
    }
    out.push_str(&unasked(db, world));
    Ok(out)
}

fn unasked(db: &Path, world: &Path) -> String {
    let mut out = String::new();
    // a World or a ledger that cannot be read says so elsewhere
    let (Ok(bundle), Ok(conn)) = (Bundle::load(world), read_older(db)) else {
        return out;
    };
    let Ok(rules) = Rules::read(&conn, &bundle) else {
        return out;
    };
    let (loose, otherwise) = rules.unasked(&conn).unwrap_or_default();
    for l in &loose {
        let _ = writeln!(
            out,
            "\n{} has a rule that you did not pick here, so no work is held to it:\n    {}",
            l.id,
            under(&l.way.line(), "    ")
        );
    }
    for h in &otherwise {
        let _ = writeln!(
            out,
            "\n{} no longer reads as you picked it. Work is still held to:\n    {}",
            h.id,
            under(&h.way.line(), "    ")
        );
    }
    if !out.is_empty() {
        out.push_str("\ntheseus asks you about this on the bridge\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use theseus_lang::Lang;

    use super::*;

    /// The bridge finds these reasons in a record by the texts of its table, and tells them in the
    /// language of whoever reads them.
    #[test]
    fn the_bridge_knows_each_reason_the_engine_gives() {
        let t = &Lang::En.reason;
        assert_eq!(SET, t.goal_set);
        assert_eq!(because(GoalStep::Reach), t.goal_reached);
        assert_eq!(because(GoalStep::Drop), t.goal_dropped);
        assert_eq!(because(GoalStep::Reopen), t.goal_reopened);
        assert_eq!(FORGOTTEN, format!("// {}", t.rule_dropped));
        let kept = format!("// {}", t.rule_kept(&"offer/3"));
        assert_eq!(format!("{PICKED}offer/3."), kept);
    }
}
