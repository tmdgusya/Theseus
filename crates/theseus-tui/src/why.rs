//! `theseus why` as the bridge unfolds it: first the story in plain words (`story.rs`), then the
//! records it is told from, from a cited record up Ariadne's thread, through the
//! execution, its run and Task, and the Canon path from the Task's concept to the Vision. Where
//! the thread breaks, the chain says so in a line of its own; it never fills a gap.

use std::collections::BTreeSet;

use rusqlite::Connection;
use serde_json::Value;
use theseus_canon::{ALL_WORK, Bundle, Concept, ThreadEnd};
use theseus_genesis::UNDECIDED;
use theseus_lang::Lang;
use theseus_ledger::{
    Base, Brief, Cap, Decider, ExecutionId, Inscription, Measure, Origin, Overrun, Proposal, Ref,
    RunId, Seq, Spend, SpendOf, Verdict, revealed,
};

use theseus_genesis::Rules;

use crate::acts;
use crate::reader::{self, Cite, Signer, Task, Watch, short};
use crate::when::{clock, moment};
use crate::worlds::{Past, Stood, Worlds, since};
use crate::{record, story, talk};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// A sentence of the story, led by its glyph.
    Told(&'static str),
    /// Where the story ends and the records behind it begin.
    Records,
    /// The record itself.
    Head,
    /// A field of the record above: `label  value`.
    Field,
    /// One knot up the thread.
    Hop,
    /// The Task the work served.
    Task,
    /// The top of the thread: the Vision.
    Vision,
    /// Where the thread breaks, or a record that does not exist.
    Broken,
    /// A field that says a spend budget ran out: act now.
    Overrun,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub depth: u16,
    pub mark: Mark,
    pub label: String,
    pub text: String,
}

/// The chain for one citation: its story, when it has one, then the records. Without a ledger
/// connection only the citation itself is known.
pub(crate) fn chain(
    conn: Option<&Connection>,
    worlds: Worlds<'_>,
    cite: &Cite,
    lang: Lang,
) -> Vec<Line> {
    let mut w = Why {
        lang,
        conn,
        bundle: worlds.now,
        worlds: Some(worlds),
        seen: BTreeSet::new(),
        out: Vec::new(),
    };
    match conn {
        None => w.push(0, Mark::Broken, "", lang.why.unreadable(&cite)),
        Some(conn) => {
            for (mark, text) in story::story(conn, worlds, cite, lang) {
                w.push(0, Mark::Told(mark.glyph), "", text);
            }
            if !w.out.is_empty() {
                w.push(0, Mark::Records, "", lang.why.records_behind);
            }
            w.cite(cite, 0);
        }
    }
    w.out
}

/// The Canon alone: the path from concept `id` up to the Vision, or where it breaks. A rule says
/// first what they said when they picked it, by the ledger.
pub fn concept(bundle: &Bundle, rules: &Rules, id: &str, lang: Lang) -> Vec<Line> {
    let mut w = Why {
        lang,
        conn: None,
        bundle,
        worlds: None,
        seen: BTreeSet::new(),
        out: Vec::new(),
    };
    if let Some(way) = rules.get(id).map(|rule| &rule.way) {
        let from = way.said_in.as_ref();
        let from = from.map_or_else(String::new, |m| format!(" · {m}"));
        w.push(
            0,
            Mark::Field,
            lang.why.you_said,
            format!("“{}”{from}", way.said),
        );
    }
    w.thread(id, None, 0);
    w.out
}

/// What a concept is on the thread: Vision, Goal, or its OKF type.
pub fn kind(c: &Concept) -> String {
    if c.is_vision() {
        return "Vision".into();
    }
    called_type(c.ty.as_deref().unwrap_or("concept")).to_owned()
}

/// A type as people call it: what holds from now on has no name but "Always".
pub fn called_type(ty: &str) -> &str {
    match ty {
        "Way" => "Always",
        other => other,
    }
}

/// Where a goal stands, when it is not simply under way.
pub(crate) fn over(c: &Concept, lang: Lang) -> Option<&'static str> {
    match c.state.as_deref() {
        Some("done") if c.is_over() => Some(lang.why.reached),
        Some(_) if c.is_over() => Some(lang.why.dropped),
        _ => None,
    }
}

pub fn title(c: &Concept) -> &str {
    c.title.as_deref().unwrap_or(c.id.as_str())
}

/// What `c` is called on a thread. The first goal lends its title to the World it began, so
/// there the Vision goes by its words: the same sentence twice would say nothing. `None`: nobody
/// has put it into words yet.
pub(crate) fn called(bundle: &Bundle, c: &Concept) -> Option<String> {
    let lent = |g: &Concept| g.id != c.id && g.is_type("Goal") && g.title == c.title;
    if !(c.is_vision() && c.title.is_some() && bundle.concepts().any(lent)) {
        return Some(title(c).to_owned());
    }
    match c.body().trim().lines().next() {
        Some(words) if !words.is_empty() && !words.starts_with(UNDECIDED) => Some(words.to_owned()),
        _ => None,
    }
}

struct Why<'a> {
    lang: Lang,
    conn: Option<&'a Connection>,
    bundle: &'a Bundle,
    /// The World as it was, for what is told of the past.
    worlds: Option<Worlds<'a>>,
    /// Records already unfolded, so a shared ancestor appears once.
    seen: BTreeSet<String>,
    out: Vec<Line>,
}

impl Why<'_> {
    fn push(&mut self, depth: u16, mark: Mark, label: &str, text: impl Into<String>) {
        self.out.push(Line {
            depth,
            mark,
            label: label.to_owned(),
            text: text.into(),
        });
    }

    fn cite(&mut self, cite: &Cite, depth: u16) {
        match cite {
            Cite::Ref(r) => self.reference(*r, depth),
            Cite::Task(id) => match self.conn.and_then(|c| reader::task(c, *id)) {
                Some(t) => self.task(&t, depth),
                None => self.push(depth, Mark::Broken, "", self.lang.why.not_here(&id)),
            },
            Cite::Other(s) => self.push(depth, Mark::Broken, "", self.lang.why.no_record(&s)),
        }
    }

    fn reference(&mut self, r: Ref, depth: u16) {
        match r {
            Ref::Task(id) => self.cite(&Cite::Task(id), depth),
            Ref::Exec(id) => self.execution(id, None, depth),
            Ref::Call(id, seq) => self.execution(id, Some(seq), depth),
            Ref::Petition(id) => {
                let Some(p) = self.conn.and_then(|c| reader::petition(c, id)) else {
                    return self.push(depth, Mark::Broken, "", self.lang.why.not_here(&id));
                };
                let state = match &p.answered_at {
                    Some(at) => self.lang.why.answered(&clock(at)),
                    None => self.lang.why.needs_you.into(),
                };
                self.push(depth, Mark::Head, "", format!("{id} · {state}"));
                self.push(
                    depth,
                    Mark::Field,
                    self.lang.why.question,
                    p.question.is(self.lang),
                );
                if let Some(a) = &p.answer {
                    self.push(depth, Mark::Field, self.lang.why.answer, a.clone());
                }
                self.push(
                    depth,
                    Mark::Hop,
                    "",
                    self.lang.why.asked_by(&p.execution, &p.seq),
                );
                self.execution(p.execution, Some(p.seq), depth + 1);
            }
            Ref::Proposal(id) => {
                let found = |c| theseus_ledger::proposal(c, id).ok().flatten();
                let Some(p) = self.conn.and_then(found) else {
                    return self.push(depth, Mark::Broken, "", self.lang.why.not_here(&id));
                };
                self.proposal(&p, depth);
                self.push(
                    depth,
                    Mark::Hop,
                    "",
                    self.lang.why.proposed_by(&p.execution, &p.seq),
                );
                self.execution(p.execution, Some(p.seq), depth + 1);
            }
            Ref::Word(id) => {
                let found = |c| theseus_ledger::told_word(c, id).ok().flatten();
                let Some(told) = self.conn.and_then(found) else {
                    return self.push(depth, Mark::Broken, "", self.lang.why.not_here(&id));
                };
                let at = clock(&told.word.at);
                match &told.word.sent {
                    Some(sent) => {
                        let head = self.lang.why.sent_at(&id, &at);
                        self.push(depth, Mark::Head, "", head);
                        self.brief(depth, sent.brief.clone());
                    }
                    None => {
                        self.push(depth, Mark::Head, "", self.lang.why.said_at(&id, &at));
                        self.push(depth, Mark::Field, self.lang.why.words, told.word.text);
                    }
                }
                for h in &told.heard {
                    let how = match h.briefed {
                        true => self.lang.why.in_briefing.to_owned(),
                        false => self.lang.why.before_step(&h.step),
                    };
                    let of = self.lang.why.heard_by(&h.run, &h.task, &how, &clock(&h.at));
                    self.push(depth, Mark::Field, self.lang.why.heard, of);
                }
                let answer = |c| theseus_ledger::answer_to(c, id).ok();
                let answer = self.conn.and_then(answer).unwrap_or_default();
                if let Some(said) = answer.said {
                    self.push(depth, Mark::Field, self.lang.why.it_said, said);
                }
                for exec in answer.did {
                    self.push(depth, Mark::Hop, "", self.lang.why.then_ran(&exec));
                }
                if let Some(message) = told.passed {
                    let to = self.lang.why.theseus_as(&message);
                    self.push(depth, Mark::Field, self.lang.why.went_to, to);
                }
                let card = told.word.sent.map(|sent| sent.card);
                if let Some(card) = card
                    && let Some(exec) = self.conn.and_then(|c| acts::offered_by(c, card))
                {
                    let picked = self.lang.why.picked_on(&card, &exec);
                    self.push(depth, Mark::Hop, "", picked);
                    self.execution(exec, None, depth + 1);
                }
                self.push(depth, Mark::Hop, "", self.lang.why.said_to(&told.word.task));
                self.cite(&Cite::Task(told.word.task), depth + 1);
            }
            Ref::Log(id) => {
                if !self.seen.insert(id.to_string()) {
                    return self.push(depth, Mark::Head, "", self.lang.why.above(&id));
                }
                let Some(e) = self.conn.and_then(|c| reader::entry(c, id)) else {
                    return self.push(depth, Mark::Broken, "", self.lang.why.not_here(&id));
                };
                let watch = if e.watch == Watch::Night {
                    self.lang.why.night_watch
                } else {
                    self.lang.why.day_watch
                };
                let signer = match &e.signer {
                    Signer::Captain => "Theseus".to_owned(),
                    Signer::Crew(s) => s.clone(),
                };
                let dream = if e.dream { " · ☾" } else { "" };
                self.push(
                    depth,
                    Mark::Head,
                    "",
                    format!(
                        "{id} · {} {} · {watch} · {} · {signer}{dream}",
                        e.day(),
                        e.time(),
                        e.kind
                    ),
                );
                self.push(depth, Mark::Field, self.lang.why.text, e.text.is(self.lang));
                if let Some(of) = e.corrects {
                    self.push(depth, Mark::Field, self.lang.why.corrects, of.to_string());
                }
                for c in &e.cites {
                    self.push(depth, Mark::Hop, "", self.lang.why.cites(&c));
                    self.cite(c, depth + 1);
                }
            }
        }
    }

    /// A proposed change: what it asks for, what was decided, and how that went.
    fn proposal(&mut self, p: &Proposal, depth: u16) {
        let stands = match (&p.decision, &p.inscription) {
            (None, _) => self.lang.why.needs_you,
            (Some(d), _) if d.verdict == Verdict::Rejected => self.lang.why.rejected,
            (_, Some((Inscription::Applied { .. }, _))) => self.lang.why.in_world,
            (_, Some((Inscription::Refused(_), _))) => self.lang.why.then_refused,
            _ => self.lang.why.not_in_yet,
        };
        let t = &self.lang.change;
        let op = match p.op() {
            "create" => t.op_add,
            "update" => t.op_change,
            "deprecate" => t.op_retire,
            other => other,
        };
        let head = format!("{} · {op} {} · {stands}", p.id, p.target);
        self.push(depth, Mark::Head, "", head);
        self.push(
            depth,
            Mark::Field,
            self.lang.why.because,
            record::reason(&p.rationale, self.lang).into_owned(),
        );
        self.header(p, depth);
        if let Some(d) = &p.decision {
            let by = match d.by {
                Decider::Human => self.lang.why.you,
                Decider::Captain => "Theseus",
            };
            let why = d
                .reason
                .as_ref()
                .map_or(String::new(), |r| format!(": {r}"));
            let verdict = match d.verdict {
                Verdict::Approved => self.lang.why.approved,
                Verdict::Rejected => self.lang.why.rejected,
            };
            let said = self.lang.why.decided_by(&verdict, &by, &clock(&d.at), &why);
            self.push(depth, Mark::Field, self.lang.why.decided, said);
        }
        match &p.inscription {
            Some((Inscription::Applied { commit }, _)) => {
                self.push(depth, Mark::Field, self.lang.why.commit, commit.clone());
            }
            Some((Inscription::Refused(why) | Inscription::Failed(why), _)) => {
                self.push(depth, Mark::Field, self.lang.why.stopped, why.is(self.lang));
            }
            _ => {}
        }
    }

    /// The header of the page as the change writes it, word for word, and as it was if it differs:
    /// where it is approved it is told in words.
    fn header(&mut self, p: &Proposal, depth: u16) {
        let Some(change) = crate::proposals::change(p) else {
            return;
        };
        let base = match &p.base {
            Base::Text(text) => text.as_str(),
            Base::Absent | Base::Unknown => "",
        };
        let was = crate::header::parts(base).1;
        let will = crate::header::parts(&change.after(base)).1;
        let lang = self.lang;
        let mut show = |label: &str, header: &str| {
            for (n, line) in header.lines().enumerate() {
                let label = if n == 0 { label } else { " " };
                self.push(depth, Mark::Field, label, revealed(line));
            }
        };
        show(lang.why.header, &will);
        if !was.is_empty() && was != will {
            show(lang.why.before, &was);
        }
    }

    fn execution(&mut self, id: ExecutionId, seq: Option<Seq>, depth: u16) {
        let Some(conn) = self.conn else { return };
        let Some(e) = reader::execution(conn, id) else {
            return self.push(depth, Mark::Broken, "", self.lang.why.not_here(&id));
        };
        if let Some(seq) = seq {
            match reader::call(conn, id, seq) {
                Some(c) => {
                    let result = c
                        .result
                        .map(|r| format!(" → {}", short(&r.to_string(), 48)))
                        .unwrap_or_default();
                    self.push(
                        depth,
                        Mark::Head,
                        "",
                        format!(
                            "{id}#{seq} · {} · {} · {}{result}",
                            c.name, c.grade, c.state
                        ),
                    );
                }
                None => {
                    let held = match reader::petition_at(conn, id, seq) {
                        Some(p) if p.open => self.lang.why.held,
                        Some(p) if p.answer.is_none() => self.lang.why.never_answered,
                        Some(_) => self.lang.why.runs_later,
                        None => self.lang.why.not_in_journal,
                    };
                    self.push(depth, Mark::Head, "", format!("{id}#{seq} · {held}"));
                }
            }
        }
        if !self.seen.insert(id.to_string()) {
            return self.push(depth, Mark::Head, "", self.lang.why.above(&id));
        }
        let waits = reader::waits(conn, id);
        let state = if waits {
            self.lang.why.needs_you.to_owned()
        } else {
            e.status.said(self.lang).to_owned()
        };
        let origin = match e.origin {
            Origin::Dream => self.lang.why.of_dream,
            Origin::Gate => self.lang.why.of_gate,
            Origin::Waking => "",
        };
        let crew = match &e.model {
            Some(m) => format!("{} · {m}", e.role),
            None => e.role.clone(),
        };
        let when = match e.ended_at.as_deref() {
            Some(end) => format!("{} → {}", clock(&e.started_at), clock(end)),
            None => self.lang.why.since(&clock(&e.started_at)),
        };
        self.push(
            depth,
            if seq.is_some() {
                Mark::Field
            } else {
                Mark::Head
            },
            if seq.is_some() {
                self.lang.why.exec
            } else {
                ""
            },
            format!("{id} · {state}{origin} · {crew} · {when}"),
        );
        if let Some(s) = e.summary(self.lang) {
            self.push(depth, Mark::Field, self.lang.why.outcome, s);
        }
        self.spend(depth, SpendOf::Execution(id), Cap::default());
        let planks: Vec<String> = e
            .plank_set
            .iter()
            .map(|(k, v)| format!("{k}@{v}"))
            .collect();
        self.push(
            depth,
            Mark::Field,
            self.lang.why.planks,
            if planks.is_empty() {
                "—".into()
            } else {
                planks.join(" · ")
            },
        );
        let calls = reader::calls(conn, id);
        let shown: Vec<String> = calls
            .iter()
            .take(6)
            .map(|c| format!("#{} {}", c.seq, c.name))
            .collect();
        let more = calls.len().saturating_sub(6);
        let more = if more > 0 {
            self.lang.why.more(&more)
        } else {
            String::new()
        };
        self.push(
            depth,
            Mark::Field,
            self.lang.why.journal,
            match calls.len() {
                0 => self.lang.why.no_calls.to_owned(),
                n => self
                    .lang
                    .why
                    .calls(n, &format!("{}{more}", shown.join(" · "))),
            },
        );
        self.shield(depth, SpendOf::Execution(id));
        for card in acts::told(conn, id, self.lang) {
            self.push(depth, Mark::Field, self.lang.why.card, card);
        }
        match reader::run_of(conn, id) {
            Some((run, task)) => {
                let state = match (&run.stop, run.ended) {
                    (Some(stop), _) => self
                        .lang
                        .why
                        .ended_as(&ending(stop["reason"].as_str(), self.lang)),
                    (None, true) => self.lang.why.ended.into(),
                    (None, false) if waits => self.lang.why.needs_you.into(),
                    (None, false) => self.lang.why.running.into(),
                };
                self.push(
                    depth,
                    Mark::Hop,
                    "",
                    format!("run/{} · {state} · {}", run.id, run.model),
                );
                if let Some((id, text)) = talk::message_of(conn, run.id) {
                    let said = format!("{id} “{}”", reader::short(&text, 80));
                    self.push(depth, Mark::Field, self.lang.why.answers, said);
                }
                self.shield(depth, SpendOf::Run(RunId(run.id)));
                let cap = reader::budgets(conn).run;
                self.spend(depth, SpendOf::Run(RunId(run.id)), cap);
                if let Some((text, overrun)) = run
                    .stop
                    .as_ref()
                    .and_then(|stop| budget_stop(stop, self.lang))
                {
                    let mark = if overrun { Mark::Overrun } else { Mark::Field };
                    self.push(depth, mark, self.lang.why.stopped, text);
                }
                if let Some(world) = run.world.as_deref().filter(|w| !same_dir(w, self.bundle)) {
                    let shown = self.bundle.root().display().to_string();
                    self.push(
                        depth,
                        Mark::Field,
                        self.lang.why.world,
                        self.lang.why.other_world(&world, &shown),
                    );
                }
                self.task(&task, depth);
            }
            None => self.push(depth, Mark::Broken, "", self.lang.why.no_run(&id)),
        }
    }

    fn task(&mut self, t: &Task, depth: u16) {
        self.push(
            depth,
            Mark::Task,
            "",
            self.lang
                .why
                .task(&t.called(self.lang), &t.stands(self.lang), &t.id),
        );
        if let Some(conn) = self.conn {
            self.shield(depth, SpendOf::Task(t.id));
            self.spend(depth, SpendOf::Task(t.id), reader::budgets(conn).task);
            self.origin(conn, t, depth);
            if let Some(role) = talk::role(conn, t.id) {
                self.push(depth, Mark::Field, self.lang.why.role, role);
            }
            let held = theseus_ledger::held_to(conn, t.id).unwrap_or_default();
            if let Some(held) = held {
                for rule in &held.rules {
                    self.push(
                        depth,
                        Mark::Field,
                        self.lang.why.held_to,
                        rule.reason(ALL_WORK),
                    );
                }
                if let Some(commit) = &held.commit {
                    let commit = commit.get(..10).unwrap_or(commit);
                    self.push(
                        depth,
                        Mark::Field,
                        self.lang.why.world,
                        self.lang.why.as_of(&commit),
                    );
                }
            }
            if let Some(said) = talk::by_order(conn, t.id, self.lang) {
                self.push(depth, Mark::Field, self.lang.why.order, said);
            }
            if let Some(said) = talk::by_pick(conn, t.id, self.lang) {
                self.push(depth, Mark::Field, self.lang.why.started, said);
            }
        }
        let stood = self.worlds.map(|worlds| worlds.of(self.conn, t.id));
        match stood {
            Some(Stood::Then(Past::World(then))) => {
                self.thread_in(&then, &t.serves, Some("serves"), depth);
                let title = then.read(&t.serves).map(title);
                let since = title.and_then(|title| since(self.bundle, &t.serves, title, self.lang));
                if let Some(since) = since {
                    self.push(depth, Mark::Field, self.lang.why.since_then, since);
                }
            }
            Some(Stood::Then(Past::Reading)) => {
                let text = self.lang.why.serves(&t.serves);
                self.push(depth, Mark::Hop, "", text);
            }
            Some(Stood::Then(Past::Lost)) => {
                self.thread(&t.serves, Some("serves"), depth);
                let by = self.lang.why.names_today;
                self.push(depth, Mark::Field, self.lang.why.names, by);
            }
            Some(Stood::Now) | None => self.thread(&t.serves, Some("serves"), depth),
        }
    }

    /// What a card showed of a talk: whose words are whose, and the messages that they are from.
    fn brief(&mut self, depth: u16, brief: Brief) {
        let lang = self.lang;
        let t = &lang.why;
        for q in brief.said {
            let said = match q.pasted {
                true => t.pasted_words(&q.words, &q.message),
                false => format!("“{}” · {}", q.words, q.message),
            };
            self.push(depth, Mark::Field, t.you_said, said);
        }
        for line in brief.added {
            self.push(depth, Mark::Field, t.added, line);
        }
    }

    /// Where a Task came from, by its records: the message, the call that offered it, and what
    /// was decided about it.
    fn origin(&mut self, conn: &Connection, t: &Task, depth: u16) {
        if let Some((exec, seq)) = story::creator(conn, t.id) {
            let run = reader::run_of(conn, exec).map(|(run, _)| run.id);
            let by = run.map_or_else(String::new, |run| format!(" · run/{run}"));
            if let Some((id, text)) = run.and_then(|run| talk::message_of(conn, run)) {
                let said = format!("{id} “{}”", short(&text, 80));
                self.push(depth, Mark::Field, self.lang.why.asked, said);
            }
            self.push(
                depth,
                Mark::Field,
                self.lang.why.offered,
                format!("{exec}#{seq}{by}"),
            );
        }
        let agreed = theseus_ledger::agreed(conn, t.id).unwrap_or_default();
        self.brief(depth, agreed.brief);
        for line in agreed.planned {
            self.push(depth, Mark::Field, self.lang.why.planned, line);
        }
        for d in story::decisions(conn, t.id) {
            let label = if d.started {
                self.lang.why.started
            } else {
                self.lang.why.not_yet
            };
            let by = if d.standing {
                self.lang.why.standing_order
            } else {
                self.lang.why.you
            };
            let text = self.lang.why.talk_by(&d.message, &moment(&d.at), &by);
            self.push(depth, Mark::Field, label, text);
        }
        if let Some(at) = story::stopped(conn, t.id) {
            self.push(
                depth,
                Mark::Field,
                self.lang.why.stopped,
                self.lang.why.by_you(&moment(&at)),
            );
        }
        if let Some(of) = story::tries(conn, t.id) {
            self.push(
                depth,
                Mark::Field,
                self.lang.why.tries,
                self.lang.why.again(&of),
            );
        }
        if let Some(p) = t.parent.and_then(|p| reader::task(conn, p)) {
            let text = format!("{} “{}”", p.id, p.called(self.lang));
            self.push(depth, Mark::Field, self.lang.why.part_of, text);
        }
    }

    /// What `of` spent, against `cap` where it caps; nothing when it made no request.
    /// Whether the commands of `of` ran behind the shield, if it was on for any of them.
    fn shield(&mut self, depth: u16, of: SpendOf<'_>) {
        let shields = self.conn.map(|conn| theseus_ledger::shields_of(conn, of));
        if let Some(told) = shields.and_then(Result::ok).and_then(|s| s.told(self.lang)) {
            self.push(depth, Mark::Field, self.lang.why.shield, told);
        }
    }

    fn spend(&mut self, depth: u16, of: SpendOf<'_>, cap: Cap) {
        let Some(conn) = self.conn else { return };
        let s = reader::spend(conn, of);
        if s.requests > 0 {
            self.push(
                depth,
                Mark::Field,
                self.lang.why.spend,
                spent(&s, &cap, self.lang),
            );
        }
    }

    /// The Canon path from `start` to the Vision, or exactly where it fails to get there. With
    /// `rel`, `start` itself is the first knot, reached by `rel`.
    fn thread(&mut self, start: &str, rel: Option<&'static str>, depth: u16) {
        self.thread_in(self.bundle, start, rel, depth);
    }

    fn thread_in(&mut self, bundle: &Bundle, start: &str, rel: Option<&'static str>, depth: u16) {
        let Some(first) = bundle.read(start) else {
            if crate::model::before_a_world(bundle, start) {
                return self.push(depth, Mark::Hop, "", self.lang.why.no_goal_yet);
            }
            return self.push(depth, Mark::Broken, "", self.lang.why.no_concept(&start));
        };
        let why = bundle.why(start).expect("the concept exists");
        let mut knots: Vec<_> = rel.map(|r| (r, first)).into_iter().collect();
        knots.extend(
            why.hops
                .iter()
                .filter_map(|h| bundle.read(h.to.as_str()).map(|c| (h.rel.as_str(), c))),
        );
        let open = self.lang.why.open;
        for (rel, c) in knots {
            let mark = if c.is_vision() {
                Mark::Vision
            } else {
                Mark::Hop
            };
            self.push(
                depth,
                mark,
                "",
                format!(
                    "{rel} {} {} · {}",
                    kind(c),
                    called(bundle, c).as_deref().unwrap_or(open),
                    c.id
                ),
            );
        }
        match why.end {
            ThreadEnd::Vision => {}
            ThreadEnd::Unreached => {
                let visions: Vec<String> = bundle
                    .concepts()
                    .filter(|c| c.is_vision())
                    .map(|c| c.id.to_string())
                    .collect();
                self.push(
                    depth,
                    Mark::Broken,
                    "",
                    self.lang.why.breaks(&why.top(), &visions.join(", ")),
                );
            }
            ThreadEnd::NoVision => {
                self.push(depth, Mark::Broken, "", self.lang.why.no_vision(&why.top()));
            }
        }
    }
}

fn same_dir(path: &str, bundle: &Bundle) -> bool {
    let canon = |p: &std::path::Path| std::fs::canonicalize(p).ok();
    canon(std::path::Path::new(path)).is_some_and(|a| Some(a) == canon(bundle.root()))
}

/// How a loop ended, by the name its record has for it.
fn ending(reason: Option<&str>, lang: Lang) -> &str {
    let t = &lang.why;
    match reason {
        Some("stop") => t.end_stop,
        Some("concluded") => t.end_concluded,
        Some("budget") => t.end_budget,
        Some("aborted") => t.end_aborted,
        Some("error") => t.end_error,
        other => other.unwrap_or("?"),
    }
}

/// Why a run stopped at a limit, and whether a spend budget ran out (rather than its turns);
/// `None` when it stopped for anything else.
fn budget_stop(stop: &Value, lang: Lang) -> Option<(String, bool)> {
    if stop["reason"] != "budget" {
        return None;
    }
    let turns = stop["turns"].as_u64().unwrap_or_default();
    let Some(spend) = stop.get("spend") else {
        return Some((talk::out_of_turns(stop).is(lang).into(), false));
    };
    let text = match serde_json::from_value::<Overrun>(spend.clone()) {
        Ok(Overrun {
            budget,
            measure: Measure::Tokens { limit, spent },
        }) => lang
            .why
            .tokens_out(&budget.said(lang), &tokens(spent), &tokens(limit), &turns),
        Ok(Overrun {
            budget,
            measure: Measure::Cost { limit, spent },
        }) => lang
            .why
            .cost_out(&budget.said(lang), &usd(spent), &usd(limit), &turns),
        Err(_) => lang.why.spend_out(&turns, &spend),
    };
    Some((text, true))
}

/// `42k / 50k tokens (84%) · $0.31 · 6 requests`: a spend, against `cap` where it caps.
pub fn spent(s: &Spend, cap: &Cap, lang: Lang) -> String {
    let mut parts = spent_on(s, cap, lang);
    parts.push(lang.why.requests(s.requests as usize));
    parts.join(" · ")
}

/// The same without the requests.
pub(crate) fn spent_on(s: &Spend, cap: &Cap, lang: Lang) -> Vec<String> {
    let t = s.tokens.total();
    let mut parts = vec![match cap.tokens {
        Some(l) => lang
            .why
            .tokens_of(&tokens(t), &tokens(l), &percent(t as f64, l as f64)),
        None => lang.why.tokens(&tokens(t)),
    }];
    let priced = s.requests - s.unpriced;
    parts.push(match (priced, cap.cost) {
        (0, _) => lang.why.no_price.into(),
        (_, Some(l)) => format!("{} / {} ({}%)", usd(s.cost), usd(l), percent(s.cost, l)),
        (_, None) => usd(s.cost),
    });
    if priced > 0 && s.unpriced > 0 {
        let last = parts.pop().unwrap_or_default();
        parts.push(lang.why.unpriced(&last, &s.unpriced));
    }
    parts
}

/// `820`, `8.2k`, `820k`, `1M`, `1.02M`: tokens in three significant digits, never rounded up.
pub fn tokens(n: u64) -> String {
    let (unit, div) = match n {
        0..1_000 => return n.to_string(),
        1_000..1_000_000 => ("k", 1_000),
        1_000_000..1_000_000_000 => ("M", 1_000_000),
        _ => ("B", 1_000_000_000),
    };
    let whole = n / div;
    let places: u32 = match whole {
        0..10 => 2,
        10..100 => 1,
        _ => 0,
    };
    let frac = n % div * 10u64.pow(places) / div;
    let mut out = whole.to_string();
    if places > 0 {
        let frac = format!("{frac:0>0$}", places as usize);
        let frac = frac.trim_end_matches('0');
        if !frac.is_empty() {
            out = format!("{out}.{frac}");
        }
    }
    format!("{out}{unit}")
}

/// `$4.20`, `$10`, `$123`: dollars in a few columns.
pub fn usd(x: f64) -> String {
    if x >= 100.0 || (x >= 1.0 && x.fract() == 0.0) {
        format!("${x:.0}")
    } else if x > 0.0 && x < 0.01 {
        "<$0.01".into()
    } else {
        format!("${x:.2}")
    }
}

/// How much of `limit` `spent` is, in whole percent, never rounded up: a cap reads 100% only
/// once it is reached.
pub fn percent(spent: f64, limit: f64) -> u64 {
    if limit <= 0.0 {
        100
    } else {
        (spent / limit * 100.0).floor() as u64
    }
}
