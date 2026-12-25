//! Work: a row for each piece of work, with the runs and steps it took beside it. What Theseus
//! runs for its own talk and its dreams is one quiet row each.

use theseus_ledger::TaskId;

use super::*;
use crate::reader::Try;
use crate::sea::Standing;
use crate::talk::Offer;

/// How many runs, and steps of each, stand beside a row.
const RUNS: usize = 4;
const STEPS: usize = 8;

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

    fn role(&self) -> &str {
        match (self.key, self.runs.first(), self.steps.first()) {
            (DeckKey::Talk | DeckKey::Dreams, ..) => "",
            (_, Some(run), _) => &run.role,
            (_, None, Some(e)) => &e.role,
            _ => "",
        }
    }
}

/// How a piece of work stands. The summary counts them in this order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stand {
    Asks,
    Works,
    Left,
    Waits,
    Blocked,
    Failed,
    Stopped,
    Part,
    Done,
}

impl Stand {
    fn counted(self, n: usize) -> &'static str {
        match self {
            Stand::Asks => needs(n),
            Stand::Works => "working",
            Stand::Left => "cut off",
            Stand::Waits => "waiting",
            Stand::Blocked => "blocked",
            Stand::Failed => "failed",
            Stand::Stopped => "stopped",
            Stand::Part => "done in part",
            Stand::Done => "done",
        }
    }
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
        out.sort_by(|a, b| b.began().cmp(a.began()));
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
            DeckKey::Talk | DeckKey::Dreams => {
                let mut execs = self.snap.execs.iter();
                let newest = execs.find(|e| self.row_of(e) == key)?;
                Some(Cite::Ref(Ref::Exec(newest.id)))
            }
        }
    }

    fn title_of(&self, key: DeckKey) -> String {
        match key {
            DeckKey::Work(t) => (self.snap.task(t)).map_or_else(String::new, |t| t.title.clone()),
            DeckKey::Talk => reader::TALK.into(),
            DeckKey::Dreams => "☾ Dreams".into(),
            _ => "Outside any work".into(),
        }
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
            let run = p.runs.first().and_then(|r| r.said.clone());
            run.or_else(|| p.steps.first().and_then(|e| e.cause()))
        };
        match status {
            TaskStatus::Active => match self.stands(id) {
                Standing::Stopping => shown(Stand::Works, "█", "stopping…"),
                Standing::Asks => shown(Stand::Asks, "▒", "needs you"),
                Standing::Works => shown(Stand::Works, "█", "working"),
                Standing::Parts => shown(Stand::Waits, "▒", "waits for its parts"),
                Standing::Starting => shown(Stand::Waits, "▒", "setting out"),
                Standing::Left => Shown {
                    why: Some(self.why_left(id)),
                    ..shown(Stand::Left, "▒", "cut off")
                },
            },
            TaskStatus::Proposed => shown(Stand::Waits, "▒", "not started"),
            TaskStatus::Replaced => shown(Stand::Stopped, "░", "replaced"),
            TaskStatus::Failed | TaskStatus::Blocked if self.snap.stopped(id) => {
                shown(Stand::Stopped, "░", "stopped")
            }
            TaskStatus::Blocked => Shown {
                why: why(),
                ..shown(Stand::Blocked, "▒", "blocked")
            },
            TaskStatus::Partial => shown(Stand::Part, "▒", "done in part"),
            TaskStatus::Done => shown(Stand::Done, "░", "done"),
            TaskStatus::Failed => Shown {
                why: why(),
                ..shown(Stand::Failed, "✗", "failed")
            },
        }
    }

    fn step_stand(&self, e: &Exec) -> Shown {
        let failed = !self.was_stopped(e) && matches!(e.status, Status::Failed | Status::Diverged);
        let (stand, glyph, word) = match e.status {
            _ if self.stopping(e) => (Stand::Works, "█", "stopping…"),
            Status::Running if self.cut_off(e) => (Stand::Left, "▒", "cut off"),
            Status::Running if self.live(e) => (Stand::Works, "█", "working"),
            Status::Running => (Stand::Waits, "▒", "setting out"),
            Status::Parked if self.snap.asks(e.id).is_some() => (Stand::Asks, "▒", "needs you"),
            Status::Parked => (Stand::Waits, "▒", "waiting"),
            Status::Done => (Stand::Done, "░", "done"),
            Status::Failed if !failed => (Stand::Stopped, "░", "stopped"),
            Status::Failed => (Stand::Failed, "✗", "failed"),
            Status::Diverged => (Stand::Failed, "✗", "did not repeat as recorded"),
        };
        Shown {
            stand,
            glyph,
            word,
            why: e.cause().filter(|_| failed),
        }
    }

    /// How long the work has been going (`quiet` once nothing came of it for a while), and when it
    /// ended once it has.
    fn time_of(&self, p: &Piece, stand: Stand) -> String {
        if let Some(q) = p.steps.first().and_then(|e| self.quiet(e)) {
            return format!("quiet {}", elapsed(q));
        }
        let (run, step) = (p.runs.first(), p.steps.first());
        let going = matches!(stand, Stand::Asks | Stand::Works);
        let since = run.and_then(|r| r.started).or(step.and_then(|e| e.started));
        if let Some(since) = since.filter(|_| going) {
            return elapsed(app::now() - since);
        }
        let ended = run.map_or(step.and_then(|e| e.ended_at.as_deref()), |r| {
            r.ended_at.as_deref()
        });
        stamp(ended.unwrap_or_else(|| p.began()))
    }

    /// `Work   1 needs you · 1 working · 4 done`: no zeros, and what needs you first, so a narrow
    /// pane drops the done before the failed. Theseus's own rows are not counted.
    fn work_summary(&self, pieces: &[Piece], w: usize, s: Sty) -> Line<'static> {
        let mut counts = std::collections::BTreeMap::<Stand, usize>::new();
        for p in pieces {
            if matches!(p.key, DeckKey::Work(_) | DeckKey::Exec(_)) {
                *counts.entry(self.stand_of(p).stand).or_default() += 1;
            }
        }
        let mut tail = String::new();
        for (stand, n) in counts {
            let gap = if tail.is_empty() { "   " } else { " · " };
            let part = format!("{gap}{n} {}", stand.counted(n));
            if width("Work") + width(&tail) + width(&part) > w {
                break;
            }
            tail.push_str(&part);
        }
        Line::from(vec![span("Work", s.bold), span(tail, s.dim)])
    }

    /// The heading and the rows of the work, `sel` marked.
    /// Returns how many rows of choices stand below the marked one.
    pub(super) fn work_rows(
        &self,
        rows: &mut Vec<Row>,
        sel: Option<DeckKey>,
        w: usize,
        s: Sty,
    ) -> usize {
        let pieces = self.pieces();
        if pieces.is_empty() {
            rows.push((Line::from(span("No work yet", s.dim)), false));
            return 0;
        }
        rows.push((self.work_summary(&pieces, w, s), false));
        let stands: Vec<Shown> = pieces.iter().map(|p| self.stand_of(p)).collect();
        let times: Vec<String> = (pieces.iter().zip(&stands))
            .map(|(p, shown)| self.time_of(p, shown.stand))
            .collect();
        let widest = |of: &mut dyn Iterator<Item = usize>| of.max().unwrap_or(0);
        let role_w = widest(&mut pieces.iter().map(|p| width(p.role()))).min(12);
        let time_w = widest(&mut times.iter().map(|t| width(t))).max(5);
        // the gutter, the glyph and the two slots; the rest is the work's
        let flex = w.saturating_sub(3 + role_w + 2 + 1 + time_w);
        let mut rows_below = 0;
        for ((p, shown), time) in pieces.iter().zip(&stands).zip(&times) {
            let marks = (p.runs.iter().map(|r| Fresh::Run(r.id)))
                .chain(p.steps.iter().map(|e| Fresh::Exec(e.id)));
            // every mark is asked for: what is on screen has been seen
            let marks: Vec<char> = marks.filter_map(|f| self.mark(f)).collect();
            let mark = marks.first().copied();
            let gutter = mark.map_or_else(|| " ".to_owned(), String::from);
            let failed = shown.stand == Stand::Failed;
            let own = !matches!(p.key, DeckKey::Work(_));
            let title = fit(&self.title_of(p.key), flex);
            let mut used = width(&title);
            let mut spans = vec![
                span(gutter, s.base),
                span(
                    format!("{} ", shown.glyph),
                    if failed { s.red } else { s.base },
                ),
                span(title, if own { s.dim } else { s.base }),
            ];
            let full = match &shown.why {
                Some(why) => format!("{}: {why}", shown.word),
                None => shown.word.to_owned(),
            };
            let quiet = !matches!(p.key, DeckKey::Work(_)) && shown.stand == Stand::Done;
            let mut below = None;
            for note in [full.as_str(), shown.word].into_iter().filter(|_| !quiet) {
                if flex >= used + 3 + width(note) {
                    used += 3 + width(note);
                    spans.push(span(format!(" · {note}"), s.dim));
                    below = shown.why.as_ref().filter(|_| note != full);
                    break;
                }
                below = Some(&full);
            }
            spans.push(span(" ".repeat(flex.saturating_sub(used)), s.base));
            spans.push(span(format!("  {}", cell(p.role(), role_w)), s.dim));
            let going = shown.stand == Stand::Works;
            let look = if going { s.base } else { s.dim };
            spans.push(span(format!(" {time:>time_w$}"), look));
            let here = sel == Some(p.key);
            rows.push((Line::from(spans), here));
            if let Some(why) = below.filter(|_| failed || shown.why.is_some()) {
                let why = span(fit(why, w.saturating_sub(3)), s.dim);
                rows.push((Line::from(vec![span("   ", s.base), why]), here));
            }
            if let DeckKey::Work(task) = p.key
                && here
            {
                let choices = self.offer_choices(task);
                if !choices.is_empty() {
                    let choices = self.deck_choice_rows(choices, w, s);
                    rows_below = choices.len();
                    rows.extend(choices.into_iter().map(|line| (line, false)));
                }
            }
        }
        let full = |n: usize| n == reader::EXEC_LIMIT;
        if full(self.snap.runs.len()) || full(self.snap.execs.len()) {
            let line = span("   Older work is not shown", s.dim);
            rows.push((Line::from(line), false));
        }
        rows_below
    }

    /// What can be picked about offered work that waits, in whichever talk it was offered.
    pub(crate) fn offer_choices(&self, task: TaskId) -> Vec<(Choice, String)> {
        let waits = |o: &&Offer| o.task == task && o.follows.is_none();
        let Some(o) = self.snap.offered.iter().find(waits) else {
            return Vec::new();
        };
        let mut out = vec![(Choice::Start(task), "Start it".to_owned())];
        if !o.put_off {
            out.push((Choice::Later(task), "Not yet".to_owned()));
        }
        out
    }

    /// What stands beside a row: how the work is, what ran for it, and how it came to this.
    pub(super) fn work_pane(&self, key: DeckKey, w: usize, s: Sty) -> Vec<Line<'static>> {
        let pieces = self.pieces();
        let Some(p) = pieces.iter().find(|p| p.key == key) else {
            return Vec::new();
        };
        let shown = self.stand_of(p);
        let time = self.time_of(p, shown.stand);
        let mut about = vec![shown.word, p.role(), &time];
        about.retain(|part| !part.is_empty());
        let mut out = Vec::new();
        let mut say = |text: &str, style| {
            let lines = wrap(text, w).into_iter();
            out.extend(lines.map(|l| Line::from(span(l, style))));
        };
        say(&self.title_of(key), s.bold);
        say(&about.join(" · "), s.dim);
        if let Some(why) = &shown.why {
            out.extend(md::lines(why, s.base, w, s));
        }
        out.push(Line::default());
        match key {
            DeckKey::Work(t) if self.snap.offered.iter().any(|o| o.task == t) => {
                let o = self.snap.offered.iter().find(|o| o.task == t);
                out.extend(o.map_or_else(Vec::new, |o| self.terms(o, w, s)));
            }
            _ => out.extend(self.ran(&p.runs, &p.steps, w, s)),
        }
        out.push(Line::default());
        if let Some(cite) = self.cite_of(key) {
            let chain = why::chain(self.reader.conn(), &self.bundle, &cite);
            out.extend(why_rows(&chain, "", w, s));
        }
        out
    }

    /// What offered work waits for, and what its crew will be told.
    fn terms(&self, o: &Offer, w: usize, s: Sty) -> Vec<Line<'static>> {
        let first = match &o.follows {
            Some(first) => format!("It comes after “{first}”"),
            None => "It waits for you to start it".to_owned(),
        };
        let mut lines = vec![(first, s.dim)];
        lines.extend(chat::agreed_lines(&o.brief).map(|l| (l, s.base)));
        lines.extend(o.pictures.iter().map(|l| (l.clone(), s.dim)));
        if self.promises(o.task) {
            lines.push((chat::PLANS.to_owned(), s.base));
        }
        let mut out = Vec::new();
        for (text, style) in lines {
            let text = wrap(&text, w).into_iter();
            out.extend(text.map(|l| Line::from(span(l, style))));
        }
        out
    }

    /// The runs of a Task, each with its steps: the newest run first, its steps in their order.
    pub(super) fn ran_for(&self, task: TaskId, w: usize, s: Sty) -> Vec<Line<'static>> {
        let key = DeckKey::Work(task);
        match self.pieces().iter().find(|p| p.key == key) {
            Some(p) => self.ran(&p.runs, &p.steps, w, s),
            None => vec![Line::from(span("Nothing ran for it yet", s.dim))],
        }
    }

    fn ran(&self, runs: &[&Try], steps: &[&Exec], w: usize, s: Sty) -> Vec<Line<'static>> {
        let line = |text: String, style| Line::from(span(fit(&text, w), style));
        let mut out = vec![line("What ran".into(), s.dim)];
        for run in runs.iter().take(RUNS) {
            let ended = run.ended_at.as_deref().map(when::clock);
            let until = ended.map_or_else(String::new, |at| format!(" to {at}"));
            let began = stamp(&run.started_at);
            out.push(line(format!("  {began}{until} · {}", run.role), s.base));
            let of = |e: &&&Exec| self.snap.exec_run.get(&e.id) == Some(&run.id);
            let own: Vec<&Exec> = steps.iter().filter(of).copied().collect();
            self.step_rows(&mut out, &own, "    ", w, s);
        }
        let loose = |e: &&&Exec| !self.snap.exec_run.contains_key(&e.id) || runs.is_empty();
        let own: Vec<&Exec> = steps.iter().filter(loose).copied().collect();
        self.step_rows(&mut out, &own, "  ", w, s);
        if runs.len() > RUNS {
            out.push(line(format!("  {} more before", runs.len() - RUNS), s.dim));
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
            out.push(Line::from(span(format!("{pad}{n} steps before"), s.dim)));
        }
        for e in steps.iter().take(STEPS).rev() {
            // a step may fail and the work go on, so it is never red
            let shown = self.step_stand(e);
            let mut text = format!("step at {} · {}", when::clock(&e.started_at), shown.word);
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
fn stamp(at: &str) -> String {
    let day = when::day(at);
    if day == when::today() {
        when::clock(at)
    } else {
        when::label(&day)
    }
}
