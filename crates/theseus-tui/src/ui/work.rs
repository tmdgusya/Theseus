//! Work: the goals, and under each the work that serves it, a row each that says how it stands.
//! Enter opens a row (`session.rs`). What Theseus runs for its own talk and its dreams is no work
//! that somebody gave, and is not listed.

use std::cmp::Ordering;

use theseus_canon::Measure;
use theseus_ledger::TaskId;

use super::*;
use crate::reader::Try;
use crate::sea::Standing;

/// How many runs, and steps of each, stand beside a row.
const RUNS: usize = 4;
const STEPS: usize = 8;
/// How many pieces of ended work are listed, and how many parts under one that is under way.
const ENDED: usize = 50;
const PARTS: usize = 4;
/// Widest what a part waits for gets beside its title; longer, it stands below.
const WAITS: usize = 30;
/// Most rows a title takes.
const TITLE: usize = 2;

/// What a row of Work is about, and what of the ledger belongs to it, newest first.
pub(crate) struct Piece<'a> {
    pub key: DeckKey,
    runs: Vec<&'a Try>,
    steps: Vec<&'a Exec>,
    /// When it was written down; for one nothing ran for yet.
    made: &'a str,
}

impl Piece<'_> {
    fn began(&self) -> &str {
        let run = self.runs.first().map(|r| r.started_at.as_str());
        let step = self.steps.first().map(|e| e.started_at.as_str());
        run.max(step).unwrap_or(self.made)
    }

    /// Newest first; what began in the same moment keeps its order from draw to draw.
    fn newest(a: &Self, b: &Self) -> Ordering {
        (b.began(), b.key).cmp(&(a.began(), a.key))
    }
}

/// A line of Work.
enum Entry<'a> {
    /// A goal, and whether there is work under it.
    Goal(&'a Concept, bool),
    /// The heading of the work that serves no goal of its own.
    Other(bool),
    /// A piece of work, and how deep it stands under what it is a part of.
    Work(Piece<'a>, Shown, usize),
    /// Parts that are not listed, and whether all of them wait to start.
    Parts(usize, bool),
    /// There is more in History.
    Older,
}

/// What a goal is called among the rows.
fn goal_key(id: &str) -> DeckKey {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    id.hash(&mut h);
    DeckKey::Goal(h.finish())
}

/// The day a goal has, and the sign that it is reached: `by 2027-01-31 · done when the inbox is
/// empty`.
fn aim(c: &Concept, lang: Lang) -> Option<String> {
    let day = c.due.as_ref().map(|day| lang.work.by_day(&day));
    let signs = c.measures.iter().filter_map(|m| match m {
        Measure::Text(when) => Some(lang.work.done_when(&when)),
        Measure::Gauge { .. } => None,
    });
    let aim: Vec<String> = day.into_iter().chain(signs).collect();
    (!aim.is_empty()).then(|| md::flat(&aim.join(" · ")))
}

/// How a piece of work stands, what is listed first first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stand {
    Asks,
    Works,
    Left,
    Waits,
    /// It has ended, whichever way.
    Ended,
    Failed,
}

struct Shown {
    stand: Stand,
    glyph: &'static str,
    word: &'static str,
    /// What went wrong, where something did.
    why: Option<String>,
}

impl Tui {
    /// The rows of Work, newest first.
    pub(crate) fn pieces(&self) -> Vec<Piece<'_>> {
        let mut out: Vec<Piece> = Vec::new();
        let mut at = std::collections::HashMap::new();
        let mut piece = |out: &mut Vec<Piece<'_>>, key: DeckKey| {
            *at.entry(key).or_insert_with(|| {
                let (runs, steps) = (Vec::new(), Vec::new());
                let made = "";
                out.push(Piece {
                    key,
                    runs,
                    steps,
                    made,
                });
                out.len() - 1
            })
        };
        for run in &self.snap.runs {
            if !self.snap.talks.contains(&run.task) {
                let i = piece(&mut out, DeckKey::Work(run.task));
                out[i].runs.push(run);
            }
        }
        for e in &self.snap.execs {
            if !self.snap.records.contains(&e.id) {
                let i = piece(&mut out, self.row_of(e));
                out[i].steps.push(e);
            }
        }
        // started, and nothing ran for it yet
        for &id in &self.snap.unbegun {
            if let Some(t) = self
                .snap
                .task(id)
                .filter(|_| !self.snap.talks.contains(&id))
            {
                let i = piece(&mut out, DeckKey::Work(id));
                out[i].made = &t.created_at;
            }
        }
        for o in &self.snap.offered {
            if let Some(t) = self.snap.task(o.task) {
                let i = piece(&mut out, DeckKey::Work(o.task));
                out[i].made = &t.created_at;
            }
        }
        out.sort_by(Piece::newest);
        out
    }

    /// The row of Work that holds `e`.
    pub(crate) fn row_of(&self, e: &Exec) -> DeckKey {
        match self.snap.exec_task.get(&e.id) {
            _ if e.origin != Origin::Waking => DeckKey::Dreams,
            Some(t) if self.snap.talks.contains(t) => DeckKey::Talk,
            Some(t) => DeckKey::Work(*t),
            None => DeckKey::Exec(e.id),
        }
    }

    /// What there is to read about a row: the work, or for Theseus's own the newest step.
    pub(crate) fn cite_of(&self, key: DeckKey) -> Option<Cite> {
        match key {
            DeckKey::Petition(p) => Some(Cite::Ref(Ref::Petition(p))),
            DeckKey::Proposal(p) => Some(Cite::Ref(Ref::Proposal(p))),
            DeckKey::Work(t) => Some(Cite::Task(t)),
            DeckKey::Exec(e) => Some(Cite::Ref(Ref::Exec(e))),
            DeckKey::Goal(_) => None,
            DeckKey::Talk | DeckKey::Dreams => {
                let mut execs = self.snap.execs.iter();
                let newest = execs.find(|e| self.row_of(e) == key)?;
                Some(Cite::Ref(Ref::Exec(newest.id)))
            }
        }
    }

    fn title_of(&self, key: DeckKey) -> String {
        match key {
            DeckKey::Work(t) => {
                (self.snap.task(t)).map_or_else(String::new, |t| self.work_title(t).to_owned())
            }
            _ => self.lang.work.own_script.into(),
        }
    }

    /// The goal a row of Work is the heading of.
    pub(crate) fn goal_of(&self, key: DeckKey) -> Option<String> {
        let mut goals = self.bundle.concepts().filter(|c| c.is_type("Goal"));
        let goal = goals.find(|c| goal_key(c.id.as_str()) == key)?;
        Some(goal.id.to_string())
    }

    /// Everything Work lists under what needs the person, in its order: the goal whose work needs
    /// them first, then those with work under way, then the rest, and last what serves no goal.
    fn entries(&self) -> Vec<Entry<'_>> {
        use std::collections::HashMap;
        let snap = &self.snap;
        let mut pieces: HashMap<DeckKey, Piece> =
            self.pieces().into_iter().map(|p| (p.key, p)).collect();
        let ended = |t: &Task| !matches!(t.status, TaskStatus::Active | TaskStatus::Proposed);
        let mut parts: HashMap<TaskId, Vec<&Task>> = HashMap::new();
        let (mut open, mut past): (Vec<&Task>, Vec<&Task>) = (Vec::new(), Vec::new());
        let shown = |t: &&Task| {
            // whoever looks for work finds the offer that took the place of the older one
            t.status != TaskStatus::Replaced && !snap.talks.contains(&t.id)
        };
        for t in snap.tasks.iter().filter(shown) {
            match t.parent.filter(|work| !snap.talks.contains(work)) {
                Some(work) => parts.entry(work).or_default().push(t),
                None if ended(t) => past.push(t),
                None => open.push(t),
            }
        }
        let mut piece = |t: &'_ Task| {
            let key = DeckKey::Work(t.id);
            let p = pieces.remove(&key).unwrap_or_else(|| Piece {
                key,
                runs: Vec::new(),
                steps: Vec::new(),
                made: snap.task(t.id).map_or("", |t| &t.created_at),
            });
            let shown = self.stand_of(&p);
            (p, shown)
        };
        // the newest of what has ended, by when it was written down
        let mut older = past.len() > ENDED;
        let past = past.into_iter().rev().take(ENDED);
        let mut works: Vec<(Option<String>, Piece, Shown)> = Vec::new();
        let mut under: HashMap<DeckKey, Vec<(Piece, Shown)>> = HashMap::new();
        for t in open.into_iter().chain(past) {
            let (p, shown) = piece(t);
            if t.status == TaskStatus::Active
                && let Some(parts) = parts.remove(&t.id)
            {
                // one that ended undone holds up what comes after it
                let done = |t: &Task| t.status == TaskStatus::Done || snap.tried.contains(&t.id);
                let parts = parts.into_iter().filter(|t| !done(t));
                under.insert(p.key, parts.map(&mut piece).collect());
            }
            works.push((self.goal_above(&t.serves), p, shown));
        }
        // a part that goes on although what it is a part of has ended
        for (work, parts) in parts {
            if snap.task(work).is_none_or(ended) {
                for t in parts.into_iter().filter(|t| !ended(t)) {
                    let (p, shown) = piece(t);
                    works.push((self.goal_above(&t.serves), p, shown));
                }
            }
        }
        for p in pieces.into_values() {
            if matches!(p.key, DeckKey::Exec(_)) {
                let shown = self.stand_of(&p);
                works.push((None, p, shown));
            }
        }
        let rank = |s: &Shown| match s.stand {
            Stand::Failed => Stand::Ended,
            other => other,
        };
        works.sort_by(|(_, a, x), (_, b, y)| {
            (rank(x).cmp(&rank(y))).then_with(|| Piece::newest(a, b))
        });
        older |= snap.runs.len() == reader::EXEC_LIMIT;

        // the goals in the order of their work, then those without any
        let mut goals: Vec<Option<String>> = Vec::new();
        for (goal, ..) in &works {
            if !goals.contains(goal) {
                goals.push(goal.clone());
            }
        }
        // what is over stands below what is not, with the work that was done for it
        goals.sort_by_key(|goal| {
            let page = goal.as_deref().and_then(|g| self.bundle.read(g));
            (goal.is_none(), page.is_some_and(Concept::is_over))
        });
        let rest = self.bundle.concepts().filter(|c| c.is_type("Goal"));
        let mut rest: Vec<&Concept> = rest
            .filter(|c| !goals.iter().flatten().any(|g| g == c.id.as_str()))
            .collect();
        rest.sort_by_key(|c| model::goal_rank(c));
        let mut out = Vec::new();
        let alone = goals.iter().all(Option::is_none) && rest.is_empty();
        for goal in goals {
            match goal.as_deref().and_then(|g| self.bundle.read(g)) {
                Some(c) => out.push(Entry::Goal(c, true)),
                None => out.push(Entry::Other(alone)),
            }
            let (own, others) = std::mem::take(&mut works)
                .into_iter()
                .partition(|(g, ..)| *g == goal);
            works = others;
            for (_, p, shown) in own {
                let mut parts = under.remove(&p.key).unwrap_or_default();
                out.push(Entry::Work(p, shown, 0));
                parts.sort_by_key(|(_, shown)| match shown.stand {
                    // before those that wait, as they wait for it
                    Stand::Ended | Stand::Failed => Stand::Left,
                    other => other,
                });
                let rest = parts.split_off(parts.len().min(PARTS));
                let waits = rest.iter().all(|(_, shown)| shown.stand == Stand::Waits);
                out.extend(parts.into_iter().map(|(p, shown)| Entry::Work(p, shown, 1)));
                if !rest.is_empty() {
                    out.push(Entry::Parts(rest.len(), waits));
                }
            }
        }
        out.extend(rest.iter().map(|c| Entry::Goal(c, false)));
        if older {
            out.push(Entry::Older);
        }
        out
    }

    /// The nearest goal that `serves` leads to; the purpose of the whole project is none.
    pub(crate) fn goal_above(&self, serves: &str) -> Option<String> {
        let goal = |id: &str| (self.bundle.read(id)).is_some_and(|c| c.is_type("Goal"));
        if goal(serves) {
            return Some(serves.to_owned());
        }
        let why = self.bundle.why(serves)?;
        let mut hops = why.hops.iter().map(|h| h.to.as_str());
        hops.find(|id| goal(id)).map(str::to_owned)
    }

    /// The rows of Work the cursor can be on, after what needs the person.
    pub(crate) fn work_keys(&self) -> Vec<DeckKey> {
        let key = |e: &Entry| match e {
            Entry::Goal(c, _) => Some(goal_key(c.id.as_str())),
            Entry::Work(p, ..) => Some(p.key),
            _ => None,
        };
        self.entries().iter().filter_map(key).collect()
    }

    fn stand_of(&self, p: &Piece) -> Shown {
        let DeckKey::Work(id) = p.key else {
            return self.step_stand(p.steps[0]);
        };
        let status = (self.snap.task(id)).map_or(TaskStatus::Proposed, |t| t.status);
        let shown = |stand, glyph, word| Shown {
            stand,
            glyph,
            word,
            why: None,
        };
        let why = || {
            let run = p
                .runs
                .first()
                .and_then(|r| Some(r.said.as_ref()?.is(self.lang).to_owned()));
            let why = run.or_else(|| p.steps.first().and_then(|e| e.cause(self.lang)));
            why.map(|w| md::flat(&w))
        };
        match status {
            TaskStatus::Active => match self.stands(id) {
                Standing::Stopping => shown(Stand::Works, "█", self.lang.work.stops),
                Standing::Asks => shown(Stand::Asks, "▒", self.lang.work.needs_you),
                Standing::Works => shown(Stand::Works, "█", self.lang.stand.working),
                Standing::Parts => Shown {
                    why: Some(self.parts_so_far(id)),
                    ..shown(Stand::Works, "▒", self.lang.work.waits_parts)
                },
                Standing::Starting => shown(Stand::Waits, "▒", self.lang.stand.setting_out),
                Standing::Left => Shown {
                    why: Some(self.why_left(id)),
                    ..shown(Stand::Left, "▒", self.lang.work.cut_off)
                },
            },
            TaskStatus::Proposed => Shown {
                why: self.held_up(id),
                ..shown(Stand::Waits, "▒", self.lang.work.not_started)
            },
            TaskStatus::Replaced => shown(Stand::Ended, "░", self.lang.status.replaced),
            TaskStatus::Failed | TaskStatus::Blocked if self.snap.stopped(id) => {
                shown(Stand::Ended, "░", self.lang.stand.stopped)
            }
            TaskStatus::Blocked => Shown {
                why: why(),
                ..shown(Stand::Failed, "▒", self.lang.stand.blocked)
            },
            TaskStatus::Partial => shown(Stand::Ended, "▒", self.lang.stand.in_part),
            TaskStatus::Done => shown(Stand::Ended, "░", self.lang.stand.done),
            TaskStatus::Failed => Shown {
                why: why(),
                ..shown(Stand::Failed, "✗", self.lang.stand.failed)
            },
        }
    }

    /// What a part that has not started waits for. An offer has its choices: of it, what it comes
    /// after, or what starting it starts too, which has to be read before it is picked.
    fn held_up(&self, task: TaskId) -> Option<String> {
        let parent = self.snap.task(task)?.parent?;
        if !self.snap.talks.contains(&parent) {
            return self.waits_for(task);
        }
        let plans = || self.promises(task).then(|| self.lang.card.plans.to_owned());
        self.after(task).or_else(plans)
    }

    fn step_stand(&self, e: &Exec) -> Shown {
        let failed = !self.was_stopped(e) && matches!(e.status, Status::Failed | Status::Diverged);
        let (stand, glyph, word) = match e.status {
            _ if self.stopping(e) => (Stand::Works, "█", self.lang.work.stops),
            Status::Running if self.cut_off(e) => (Stand::Left, "▒", self.lang.work.cut_off),
            Status::Running if self.live(e) => (Stand::Works, "█", self.lang.stand.working),
            Status::Running => (Stand::Waits, "▒", self.lang.stand.setting_out),
            Status::Parked if self.snap.asks(e.id).is_some() => {
                (Stand::Asks, "▒", self.lang.work.needs_you)
            }
            Status::Parked => (Stand::Waits, "▒", self.lang.work.waiting),
            Status::Done => (Stand::Ended, "░", self.lang.stand.done),
            Status::Failed if !failed => (Stand::Ended, "░", self.lang.stand.stopped),
            Status::Failed => (Stand::Failed, "✗", self.lang.stand.failed),
            Status::Diverged => (Stand::Failed, "✗", self.lang.work.not_repeated),
        };
        Shown {
            stand,
            glyph,
            word,
            why: e.cause(self.lang).filter(|_| failed),
        }
    }

    /// How it stands in words, and for how long or since when: `working · 4 min`, `done 14:02`.
    fn said_of(&self, p: &Piece, shown: &Shown) -> String {
        let word = shown.word;
        if let Some(q) = p.steps.first().and_then(|e| self.quiet(e)) {
            return self.lang.work.quiet(&word, &session::lasted(q, self.lang));
        }
        let (run, step) = (p.runs.first(), p.steps.first());
        match shown.stand {
            Stand::Asks | Stand::Works => {
                let since = run.and_then(|r| r.started);
                match since.or(step.and_then(|e| e.started)) {
                    Some(since) => format!(
                        "{word} · {}",
                        session::lasted(app::now() - since, self.lang)
                    ),
                    None => word.to_owned(),
                }
            }
            Stand::Left | Stand::Waits => word.to_owned(),
            Stand::Ended | Stand::Failed => {
                let ended = run.map_or(step.and_then(|e| e.ended_at.as_deref()), |r| {
                    r.ended_at.as_deref()
                });
                format!(
                    "{word} {}",
                    stamp(ended.unwrap_or_else(|| p.began()), self.lang)
                )
            }
        }
    }

    /// The goals and the work, `sel` marked. Returned: how many rows of choices stand under it.
    pub(super) fn work_rows(
        &self,
        rows: &mut Vec<Row>,
        sel: Option<DeckKey>,
        w: usize,
        s: Sty,
    ) -> usize {
        let mut below = 0;
        let mut air = false;
        for entry in self.entries() {
            match entry {
                Entry::Goal(c, busy) => {
                    if air {
                        rows.push((Line::default(), false));
                    }
                    let here = sel == Some(goal_key(c.id.as_str()));
                    let over = why::over(c, self.lang);
                    let said = match over {
                        Some(over) => format!(" · {over}"),
                        None if busy => String::new(),
                        None => self.lang.work.nothing_for_it.into(),
                    };
                    let look = if over.is_some() { s.dim } else { s.bold };
                    let title = fit(why::title(c), w.saturating_sub(1 + width(&said)).max(8));
                    let line = vec![span(format!(" {title}"), look), span(said, s.dim)];
                    rows.push((clip(line, w), here));
                    if let Some(aim) = aim(c, self.lang).filter(|_| over.is_none()) {
                        let aim = fit(&aim, w.saturating_sub(3));
                        rows.push((Line::from(span(format!("   {aim}"), s.dim)), here));
                    }
                    air = busy;
                }
                Entry::Other(alone) => {
                    if air && !alone {
                        rows.push((Line::default(), false));
                    }
                    if !alone {
                        rows.push((Line::from(span(self.lang.work.other, s.bold)), false));
                    }
                }
                Entry::Parts(n, waits) => {
                    let more = match waits {
                        true => self.lang.work.more_waiting(n),
                        false => self.lang.work.more_parts(n),
                    };
                    let line = span(format!("     {more}"), s.dim);
                    rows.push((Line::from(line), false));
                }
                Entry::Older => {
                    let line = span(self.lang.work.older, s.dim);
                    rows.push((Line::default(), false));
                    rows.push((Line::from(line), false));
                }
                Entry::Work(p, shown, deep) => {
                    let here = sel == Some(p.key);
                    self.work_row(rows, &p, &shown, deep, here, w, s);
                    if let DeckKey::Work(task) = p.key
                        && here
                    {
                        let acts = self.work_acts(task);
                        let again = acts.iter().any(|(c, _)| matches!(c, Choice::Again(_)));
                        let mut choices = self.deck_choice_rows(acts, w, s);
                        // read before it is picked
                        if again && self.promises(task) {
                            let line = fit(self.lang.card.plans, w.saturating_sub(5));
                            choices.insert(0, Line::from(span(format!("     {line}"), s.dim)));
                        }
                        below = choices.len();
                        rows.extend(choices.into_iter().map(|line| (line, false)));
                    }
                    air = true;
                }
            }
        }
        below
    }

    /// A piece of work: what it is, whole or nearly, how it stands, and what goes on in it.
    #[allow(clippy::too_many_arguments)]
    fn work_row(
        &self,
        rows: &mut Vec<Row>,
        p: &Piece,
        shown: &Shown,
        deep: usize,
        here: bool,
        w: usize,
        s: Sty,
    ) {
        let marks = (p.runs.iter().map(|r| Fresh::Run(r.id)))
            .chain(p.steps.iter().map(|e| Fresh::Exec(e.id)));
        // every mark is asked for: what is on screen has been seen
        let marks: Vec<char> = marks.filter_map(|f| self.mark(f)).collect();
        let gutter = marks
            .first()
            .map_or_else(|| " ".to_owned(), char::to_string);
        let pad = "  ".repeat(deep);
        let failed = shown.stand == Stand::Failed;
        let mut said = self.said_of(p, shown);
        let mut why = shown.why.clone();
        // what a part waits for says more than that it has not started
        if shown.stand == Stand::Waits
            && let Some(waits) = why.take_if(|why| width(why) <= WAITS)
        {
            said = waits;
        }
        let lead = 3 + pad.len();
        let room = w.saturating_sub(lead + width(&said) + 3).max(8);
        let mut title = wrap(&self.title_of(p.key), room);
        if title.len() > TITLE {
            title.truncate(TITLE);
            if let Some(last) = title.last_mut() {
                *last = fit(&format!("{last} …"), room);
            }
        }
        for (i, part) in title.into_iter().enumerate() {
            let mut line = match i {
                0 => vec![
                    span(format!("{gutter}{pad}"), s.base),
                    span(
                        format!("{} ", shown.glyph),
                        if failed { s.red } else { s.base },
                    ),
                ],
                _ => vec![span(" ".repeat(lead), s.base)],
            };
            let gap = w.saturating_sub(lead + width(&part) + width(&said) + 1);
            line.push(span(part, s.base));
            if i == 0 {
                let look = match shown.stand {
                    Stand::Asks => s.red,
                    Stand::Works => s.base,
                    _ => s.dim,
                };
                line.extend([span(" ".repeat(gap), s.base), span(said.clone(), look)]);
            }
            rows.push((Line::from(line), here));
        }
        let goes = match p.key {
            DeckKey::Work(t) if shown.stand == Stand::Works => self
                .doing
                .get(&t)
                .map(|(what, _)| what.is(self.lang).to_owned()),
            _ => None,
        };
        if let Some(what) = why.or(goes) {
            let what = fit(&md::flat(&what), w.saturating_sub(lead + 2));
            let line = vec![span(" ".repeat(lead + 2), s.base), span(what, s.dim)];
            rows.push((Line::from(line), here));
        }
    }

    /// A Task by its title, unless that only says its goal's over again, right under it.
    fn work_title<'a>(&self, t: &'a Task) -> &'a str {
        let goal = self.bundle.read(&t.serves).filter(|c| c.is_type("Goal"));
        let same = goal.is_some_and(|g| g.title.as_deref() == Some(t.title.as_str()));
        let part = t.parent.is_some_and(|p| !self.snap.talks.contains(&p));
        match same && !part {
            true => self.lang.work.work_on_it,
            false => t.called(self.lang),
        }
    }

    /// The runs of a Task, each with its steps: the newest run first, its steps in their order.
    pub(super) fn ran_for(&self, task: TaskId, w: usize, s: Sty) -> Vec<Line<'static>> {
        let key = DeckKey::Work(task);
        match self.pieces().iter().find(|p| p.key == key) {
            Some(p) => self.ran(&p.runs, &p.steps, w, s),
            None => vec![Line::from(span(self.lang.work.nothing_ran, s.dim))],
        }
    }

    fn ran(&self, runs: &[&Try], steps: &[&Exec], w: usize, s: Sty) -> Vec<Line<'static>> {
        let line = |text: String, style| Line::from(span(fit(&text, w), style));
        let mut out = vec![line(self.lang.work.what_ran.into(), s.dim)];
        for run in runs.iter().take(RUNS) {
            let ended = run.ended_at.as_deref().map(when::clock);
            let until = ended.map_or_else(String::new, |at| self.lang.work.until(&at));
            let began = stamp(&run.started_at, self.lang);
            out.push(line(format!("  {began}{until} · {}", run.role), s.base));
            let of = |e: &&&Exec| self.snap.exec_run.get(&e.id) == Some(&run.id);
            let own: Vec<&Exec> = steps.iter().filter(of).copied().collect();
            self.step_rows(&mut out, &own, "    ", w, s);
        }
        let loose = |e: &&&Exec| !self.snap.exec_run.contains_key(&e.id) || runs.is_empty();
        let own: Vec<&Exec> = steps.iter().filter(loose).copied().collect();
        self.step_rows(&mut out, &own, "  ", w, s);
        if runs.len() > RUNS {
            out.push(line(
                self.lang.work.more_before(&(runs.len() - RUNS)),
                s.dim,
            ));
        }
        out
    }

    fn step_rows(
        &self,
        out: &mut Vec<Line<'static>>,
        steps: &[&Exec],
        pad: &str,
        w: usize,
        s: Sty,
    ) {
        if steps.len() > STEPS {
            let n = steps.len() - STEPS;
            out.push(Line::from(span(
                format!("{pad}{}", self.lang.work.steps_before(&n)),
                s.dim,
            )));
        }
        for e in steps.iter().take(STEPS).rev() {
            // a step may fail and the work go on, so it is never red
            let shown = self.step_stand(e);
            let mut text = self
                .lang
                .work
                .step_at(&when::clock(&e.started_at), &shown.word);
            if let Some(why) = &shown.why {
                text.push_str(&format!(": {why}"));
            }
            let room = w.saturating_sub(pad.len() + 2);
            out.push(Line::from(vec![
                span(pad.to_owned(), s.base),
                span(format!("{} ", shown.glyph), s.dim),
                span(fit(&text, room), s.dim),
            ]));
        }
    }
}

/// `14:02` today, `Dec 19` before that.
pub(super) fn stamp(at: &str, lang: Lang) -> String {
    let day = when::day(at);
    if day == when::today() {
        when::clock(at)
    } else {
        when::label(&day, lang)
    }
}
