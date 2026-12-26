//! A piece of work, opened (`session.rs`), as it is drawn: what it is and how it stands on top,
//! what can be done above the box, and between them the talk of its crew. Only the rows on screen
//! are drawn, and an entry is laid out again only when it changed.

use std::hash::{DefaultHasher, Hash, Hasher};

use theseus_lang::Lang;
use theseus_ledger::{TaskId, Told as Word};

use super::chat::{Said, bare, lead_to};
use super::question::rows_of;
use super::work::stamp;
use super::*;
use crate::acts::State;
use crate::changed::Brief;
use crate::sea::Standing;
use crate::session::{Entry, Place, Session, What};
use crate::steps::{Detail, Step};
use crate::talk::{self, Reply};

/// The answer to a message is still to come, or being given.
pub(super) fn still_answers(said: &talk::What) -> bool {
    matches!(
        said,
        talk::What::Said {
            reply: Reply::Open(_) | Reply::Waiting,
            ..
        }
    )
}

/// Something it offers can still be picked, and what that does may change meanwhile.
pub(super) fn waits_for_a_pick(said: &talk::What) -> bool {
    matches!(said, talk::What::Said { offers, acts, .. }
        if offers.iter().any(|o| o.status == TaskStatus::Proposed)
            || acts.iter().any(|a| a.state == State::Open))
}

/// Says that the rows of `out` from `from` on are what the choices of the card `of` are about.
fn about(out: &mut [Said], from: usize, of: Choice) {
    out[from..]
        .iter_mut()
        .for_each(|row| row.about = Some(of.card()));
}

/// The rows of the page, whether they are in sight or not.
fn all_rows<'a>(session: &'a Session, end: &'a [Said]) -> Vec<&'a Said> {
    let entries = session.entries.iter().filter_map(|e| e.rows.as_ref());
    entries.flatten().chain(end).collect()
}

/// Most rows the title takes.
const TITLE: usize = 2;

/// `title` on top of a page, on no more than [`TITLE`] rows.
pub(super) fn titled(title: &str, w: usize, s: Sty) -> Vec<Line<'static>> {
    let mut rows = wrap(title, w);
    if rows.len() > TITLE {
        rows.truncate(TITLE);
        if let Some(last) = rows.last_mut() {
            *last = format!("{}…", fit(last, w.saturating_sub(1)).trim_end_matches('…'));
        }
    }
    let row = |row| Line::from(span(row, s.bold));
    rows.into_iter().map(row).collect()
}

/// Rows a page must have for a row of air above what can be done.
const AIR: u16 = 14;
/// Rows that a page keeps for what it says, however low it is: a pick that takes words counts only
/// once they were read there. What is around them gives way.
const SAYS: usize = 2;

/// Cuts the head of a low page down to `most` rows. The title goes last, for the box names the work
/// too. `picked`: its last row is under the cursor, and goes after all others.
fn cut_head(head: &mut Vec<Line>, most: usize, picked: bool) {
    while head.len() > most {
        let last = head.len() - 1;
        head.remove(last - usize::from(picked && last > 0));
    }
}

/// Which `most` of `rows` rows of buttons are there, with the row `picked` among them.
fn in_sight(rows: usize, most: usize, picked: Option<usize>) -> std::ops::Range<usize> {
    let shown = rows.min(most);
    let from = picked.map_or(0, |at| (at + 1).saturating_sub(shown));
    from..from + shown
}

impl Tui {
    pub(super) fn session_view(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let Some(task) = self.work_open() else {
            return;
        };
        let choices = self.work_choices(task);
        // out of its place while it is drawn: its rows are laid out with what else is on screen
        let Some(mut session) = self.sessions.remove(&task) else {
            return;
        };
        let col = Rect {
            y: area.y,
            height: area.height,
            ..chat::column(buf.area)
        };
        let w = usize::from(col.width.saturating_sub(4));
        // the talk it came from stands in the head
        let choices: Vec<_> = (choices.into_iter())
            .filter(|(c, _)| *c != Choice::Talk(task))
            .collect();
        let words: Vec<String> = choices.iter().map(|(_, word)| word.clone()).collect();
        let rows = rows_of(&words, w, 2);
        let picked = choices.iter().position(|(c, _)| session.pick == Some(*c));
        let picked = picked.and_then(|i| rows.iter().position(|row| row.contains(&i)));
        let high = usize::from(col.height);
        let on_talk = session.from.is_some() && session.pick == Some(Choice::Talk(task));
        let kept = SAYS + usize::from(on_talk);
        let buttons = in_sight(rows.len(), high.saturating_sub(kept), picked);
        let foot = buttons.len() as u16;
        let mut head = self.session_head(&session, usize::from(col.width), s);
        let most = high.saturating_sub(buttons.len() + SAYS);
        cut_head(&mut head, most, on_talk);
        for (i, line) in head.iter().enumerate() {
            put(buf, col, i as u16, line);
        }
        for (dy, row) in rows[buttons].iter().enumerate() {
            let mut spans = Vec::new();
            for &i in row {
                let here = session.pick == Some(choices[i].0);
                let style = if here { self.cursor(s) } else { s.button };
                let word = fit(&words[i], w.saturating_sub(2));
                spans.extend([span(format!(" {word} "), style), span("  ", s.base)]);
            }
            let at = Rect {
                x: col.x + 1,
                width: col.width - 1,
                ..col
            };
            let y = col.height.saturating_sub(foot) + dy as u16;
            put(buf, at, y, &Line::from(spans));
        }
        let top = (head.len() + usize::from(head.len() < most)) as u16;
        let air = col.height >= AIR && col.height > top + foot + SAYS as u16;
        let under = top + foot + u16::from(air);
        let body = Rect {
            y: col.y + top,
            height: col.height.saturating_sub(under),
            ..col
        };
        self.session_body(buf, body, &mut session, w, s);
        self.sessions.insert(task, session);
        self.wrapped.borrow_mut().sweep();
        self.saw_end(task);
    }

    /// What the work is, whole, in a line how it stands and what it took, and in another where in
    /// the talk it came from.
    fn session_head(&self, session: &Session, w: usize, s: Sty) -> Vec<Line<'static>> {
        let title = (self.snap.task(session.task)).map_or("", |t| t.called(self.lang));
        let mut out = titled(title, w, s);
        let mut line = self.state_of(session, s);
        if session.spend.tokens.total() > 0 {
            // how many requests it took is for the page that says why
            let cap = theseus_ledger::Cap::default();
            let spend = why::spent_on(&session.spend, &cap, self.lang).join(" · ");
            line.push(span(format!(" · {spend}"), s.dim));
        }
        out.push(clip(line, w));
        if let Some(from) = &session.from {
            let picked = session.pick == Some(Choice::Talk(session.task));
            let style = if picked { self.cursor(s) } else { s.dim };
            let at = stamp(&from.at, self.lang);
            let text = self.lang.behind.from_talk(&at, &md::flat(&from.text));
            let text = format!("▸ {text}");
            out.push(Line::from(span(fit(&text, w), style)));
        }
        out
    }

    /// How the work stands, in words.
    fn state_of(&self, session: &Session, s: Sty) -> Vec<Span<'static>> {
        let task = session.task;
        let Some(t) = self.snap.task(task) else {
            return Vec::new();
        };
        let ran = session.ran.as_ref();
        let took = |stand: &str| match ran {
            Some((from, Some(to), Some(at))) => {
                let took = lasted(to - from, self.lang);
                self.lang.open.took(&stand, &stamp(at, self.lang), &took)
            }
            _ => stand.to_owned(),
        };
        let since = || match ran {
            Some((from, ..)) => format!(" · {}", lasted(app::now() - from, self.lang)),
            None => String::new(),
        };
        let dim = |text: String| vec![span(text, s.dim)];
        match t.status {
            TaskStatus::Active => match self.stands(task) {
                Standing::Stopping => dim(self.lang.work.stops.into()),
                Standing::Asks => vec![span(self.lang.open.needs_you, s.red)],
                Standing::Works => vec![span(
                    format!("{}{}", self.lang.stand.working, since()),
                    s.base,
                )],
                Standing::Parts => dim(self.parts_so_far(task)),
                Standing::Starting => dim(self.lang.stand.setting_out.into()),
                Standing::Left => dim(self.why_left(task)),
            },
            TaskStatus::Proposed => dim(match self.waits_for(task) {
                Some(waits) => self.lang.open.not_started(&waits),
                None => self.lang.work.not_started.into(),
            }),
            TaskStatus::Replaced => dim(self.lang.open.newer_offer.into()),
            _ if self.snap.stopped(task) => dim(took(self.lang.stand.stopped)),
            TaskStatus::Done => dim(took(self.lang.stand.done)),
            TaskStatus::Partial => dim(took(self.lang.stand.in_part)),
            TaskStatus::Blocked => dim(took(self.lang.open.stuck)),
            TaskStatus::Failed => {
                let took = took("");
                vec![span(self.lang.open.did_not_work, s.red), span(took, s.dim)]
            }
        }
    }

    fn session_body(&self, buf: &mut Buffer, body: Rect, session: &mut Session, w: usize, s: Sty) {
        let mut look = DefaultHasher::new();
        let status = self.snap.task(session.task).map(|t| t.status);
        (w, format!("{:?}{:?}{status:?}", s.base, s.dim)).hash(&mut look);
        let look = look.finish();
        if look != session.look {
            session.look = look;
            session.entries.iter_mut().for_each(|e| e.rows = None);
        }
        for i in 0..session.entries.len() {
            // a picture may still be on its way
            let moves = match &session.entries[i].what {
                What::Words(text) => text.contains("!["),
                What::Asked(said) => still_answers(said) || waits_for_a_pick(said),
                What::Told(word, _) => word.heard.is_empty(),
                _ => false,
            };
            if session.entries[i].rows.is_none() || moves {
                let mut rows = Vec::new();
                let spots = self.entry_rows(&mut rows, session, &session.entries[i], w, s);
                session.entries[i].spots = spots;
                session.entries[i].rows = Some(rows);
            }
        }
        let mut end = Vec::new();
        self.session_end(&mut end, session, w, s);

        let mut n = 0;
        session.starts.clear();
        for e in &session.entries {
            session.starts.push(n);
            n += e.rows.as_ref().map_or(0, Vec::len);
        }
        let ends = n;
        session.rows = n + end.len();
        session.height = usize::from(body.height);
        let last = session.rows.saturating_sub(session.height);
        let start = |place: &Place| session.entries.iter().position(|e| e.place == *place);
        let mut first = match &session.top {
            Some((place, row)) => start(place).map_or(last, |i| session.starts[i] + row),
            None => last,
        };
        let cursor = session.at.as_ref().and_then(|(place, n)| {
            let i = start(place)?;
            let spot = session.entries[i].spots.iter().find(|(m, _)| m == n)?;
            Some(session.starts[i] + spot.1)
        });
        if std::mem::take(&mut session.reveal)
            && let Some(row) = cursor
            && !(first..first + session.height).contains(&row)
        {
            first = row.saturating_sub(session.height / 3);
        }
        session.first = first.min(last);
        let takes = session.pick.filter(|c| c.takes_words());
        let to = takes.filter(|_| std::mem::take(&mut session.goes_on));
        let to = to.and_then(|choice| {
            let all = all_rows(session, &end);
            let cards = read::about(&all);
            let card = read::card_of(&cards, choice.card())?;
            let new = session.read.unread(&all, card)?;
            Some(read::goes_on(card, new, session.height))
        });
        if let Some(row) = to {
            session.scroll(row);
        }
        let first = session.first;

        // the entries in sight, and what stands under them
        let from = session
            .starts
            .partition_point(|s| *s <= first)
            .saturating_sub(1);
        let mut shown: Vec<&Said> = Vec::new();
        let mut skip = first - session.starts.get(from).copied().unwrap_or(0).min(first);
        for rows in session.entries[from..]
            .iter()
            .filter_map(|e| e.rows.as_ref())
        {
            let room = session.height.saturating_sub(shown.len());
            if room == 0 {
                break;
            }
            shown.extend(rows.iter().skip(skip).take(room));
            skip = skip.saturating_sub(rows.len());
        }
        let room = session.height - shown.len();
        shown.extend(end.iter().skip(first.saturating_sub(ends)).take(room));
        // the last row says how much is below, unless it is the only one
        let below = match session.height {
            0 | 1 => 0,
            _ => session.rows - (first + shown.len()),
        };
        if below > 0 {
            shown.pop();
        }
        let mut read = std::mem::take(&mut session.read);
        let all = all_rows(session, &end);
        let cards = read::about(&all);
        let card = takes.and_then(|c| read::card_of(&cards, c.card()));
        read.drawn(&all, &cards, first..first + shown.len(), card);
        let hidden = takes.is_some_and(|c| !read.whole(c.card()));
        self.hang(buf, body, &shown);
        for i in 0..shown.len() {
            if cursor == Some(first + i) && session.pick.is_none() {
                let row = Rect {
                    x: body.x + 2,
                    y: body.y + i as u16,
                    width: body.width.saturating_sub(2),
                    height: 1,
                };
                buf.set_style(row, self.at(s));
            }
        }
        if below > 0 && body.height > 0 {
            let more = Line::from(vec![
                span(format!(" {} · ", self.lang.view.below(&(below + 1))), s.dim),
                span("End", s.bold),
                span(format!("{} ", self.lang.view.latest), s.dim),
            ]);
            let mw = more.width() as u16;
            let y = body.y + body.height - 1;
            buf.set_line(body.x + body.width.saturating_sub(mw), y, &more, mw);
        }
        (session.read, session.hidden) = (read, hidden);
    }

    /// Draws `shown` from the top of `body`, each with what hangs on the thread.
    pub(super) fn hang(&self, buf: &mut Buffer, body: Rect, shown: &[&Said]) {
        for (i, said) in shown.iter().enumerate() {
            let y = body.y + i as u16;
            buf.set_span(body.x, y, &said.knot, 1);
            let line = Rect {
                x: body.x + 3,
                y,
                width: body.width.saturating_sub(3),
                height: 1,
            };
            put(buf, line, 0, &said.line());
            for (from, cols, to) in said.links() {
                lead_to(buf, (line.x + from, y), *cols, to);
            }
        }
        self.draw_pictures(buf, shown, (body.x + 3, body.y));
    }

    /// The rows of an entry; returned: which of them the cursor can be on.
    fn entry_rows(
        &self,
        out: &mut Vec<Said>,
        session: &Session,
        e: &Entry,
        w: usize,
        s: Sty,
    ) -> Vec<(usize, usize)> {
        let mut spots = Vec::new();
        let thread = || span("│", s.dim);
        match &e.what {
            What::Begun if session.older => {
                out.push(Said::new(thread(), span(self.lang.open.before, s.dim)));
            }
            What::Begun => {
                for (mark, text) in session.begun(self.lang) {
                    let knot = match mark.glyph.trim_end() {
                        "│" => thread(),
                        glyph => span(glyph, s.base),
                    };
                    let look = if mark.own { s.bold } else { s.dim };
                    self.block(out, knot, text, look, w, s);
                }
                let task = self.snap.task(session.task);
                if task.is_none_or(|t| t.status != TaskStatus::Proposed) {
                    self.told_its_crew(out, session, w, s);
                }
            }
            What::Words(text) => {
                out.push(bare(s));
                self.written(out, thread(), text, s.base, w, s);
            }
            What::Asked(said) => {
                let crew =
                    (self.snap.task(session.task)).is_some_and(|t| t.status == TaskStatus::Active);
                self.asked_here(out, said, e.place.2, crew, w, s);
            }
            What::Told(word, to) => {
                out.push(bare(s));
                if let Some(sent) = &word.word.sent {
                    let t = &self.lang.behind;
                    let line = to.as_ref().map(|work| t.passed_on_to_all(work));
                    let line = line.unwrap_or_else(|| t.passed_on.into());
                    self.block(out, span("●", s.base), &line, s.bold, w, s);
                    self.agreed(out, &sent.brief, w, s);
                    self.block(out, thread(), &self.word_stands(session, word), s.dim, w, s);
                    return spots;
                }
                let text = match to {
                    Some(title) => self.lang.open.you_to_all(&title, &word.word.text),
                    None => self.lang.open.you(&word.word.text),
                };
                self.block(out, span("●", s.base), &text, s.bold, w, s);
                self.block(out, thread(), &self.word_stands(session, word), s.dim, w, s);
            }
            What::Turned(text) => {
                out.push(bare(s));
                self.block(out, thread(), text.is(self.lang), s.dim, w, s);
            }
            What::Ended => self.result(out, session, w, s),
            What::Nothing => {}
            What::Step(step, asked, parts) => {
                let ask = |out: &mut Vec<Said>| {
                    asked.iter().for_each(|p| self.asked_rows(out, *p, w, s));
                };
                if step.asked_first {
                    ask(out);
                }
                let phrases = step.phrases(self.lang).join(", ");
                if !phrases.is_empty() {
                    spots.push((0, out.len()));
                    self.unfolded(out, &phrases, e.open.as_deref(), w, s);
                }
                if !step.asked_first {
                    ask(out);
                }
                for (i, part) in parts.iter().enumerate() {
                    spots.push((i + 1, out.len()));
                    out.push(self.part_row(*part, w, s));
                }
            }
        }
        spots
    }

    /// A step in one sentence, and everything it did when it is unfolded.
    fn unfolded(
        &self,
        out: &mut Vec<Said>,
        phrases: &str,
        open: Option<&[Detail]>,
        w: usize,
        s: Sty,
    ) {
        let thread = || span("│", s.dim);
        let sign = if open.is_some() { "▾ " } else { "▸ " };
        let row = vec![span(sign, s.dim), span(fit(phrases, w - 2), s.dim)];
        out.push(Said::new(thread(), row));
        for detail in open.unwrap_or_default() {
            let (lead, text, style) = match detail {
                Detail::Did(text) => ("    ", text.is(self.lang).to_owned(), s.base),
                Detail::Printed(text) => ("      ", untab(text), s.dim),
                Detail::Cut(n) => ("      ", self.lang.open.lines_cut(n), s.dim),
            };
            for row in wrap(&text, w.saturating_sub(lead.len())) {
                let row = vec![span(lead, s.base), span(row, style)];
                out.push(Said::new(thread(), row));
            }
        }
    }

    /// How far a word to the crew came.
    fn word_stands(&self, session: &Session, word: &Word) -> String {
        let task = session.task;
        let own = word.heard.iter().find(|h| h.task == task);
        if let Some(h) = own.or(word.heard.first()) {
            let title = (self.snap.task(h.task)).map_or("", |t| t.called(self.lang));
            let by = match h.task == task {
                true => self.lang.open.heard.to_owned(),
                false => self.lang.open.heard_by(&title),
            };
            let when = match h.briefed {
                true => self.lang.open.at_start.to_owned(),
                false => self.lang.open.at_step(&h.step),
            };
            let end = match word.passed {
                Some(_) => self.lang.open.so_i_answer,
                None => "",
            };
            return self.lang.open.heard_when(&by, &when, &end);
        }
        if word.passed.is_some() || !session.takes {
            let ended = match self.snap.stopped(task) {
                true => self.lang.open.had_stopped,
                false => self.lang.open.had_ended,
            };
            let next = match word.passed {
                Some(_) => self.lang.open.i_answer,
                None => "",
            };
            return self.lang.open.not_heard(&ended, &next);
        }
        self.lang.open.sent(&self.hears_when(task))
    }

    /// When the crew of `task` hears what is said to it now.
    fn hears_when(&self, task: TaskId) -> &'static str {
        match self.stands(task) {
            Standing::Asks => self.lang.open.once_answered,
            Standing::Parts => self.lang.open.parts_hear,
            Standing::Left | Standing::Starting => self.lang.open.goes_on,
            Standing::Works | Standing::Stopping => self.lang.open.after_step,
        }
    }

    /// Whom the box of opened work talks to, in `w` columns.
    pub(super) fn crew_title(&self, task: TaskId, title: &str, w: usize) -> String {
        const LEAST: usize = 12;
        let takes = self.sessions.get(&task).is_some_and(|x| x.takes);
        let to = |title: &str| match takes {
            true => self.lang.open.to_crew(&title),
            false => self.lang.open.to_theseus(&title),
        };
        let end = match takes {
            true => format!("· {} ", self.hears_when(task)),
            false => String::new(),
        };
        let room = w.saturating_sub(width(&to("")) + 3);
        let end = match room >= width(&end) + LEAST.min(width(title)) {
            true => end,
            false => String::new(),
        };
        let title = fit(title, room.saturating_sub(width(&end)));
        format!(" {} {end}", to(&title))
    }

    /// What was said about the work, what Theseus answered and what it offers. The buttons stand at
    /// the foot of the page. `crew`: somebody is at work who does not hear it.
    pub(super) fn asked_here(
        &self,
        out: &mut Vec<Said>,
        said: &talk::What,
        id: i64,
        crew: bool,
        w: usize,
        s: Sty,
    ) {
        let talk::What::Said {
            text,
            passed,
            reply,
            offers,
            acts,
            ..
        } = said
        else {
            return;
        };
        let thread = || span("│", s.dim);
        out.push(bare(s));
        if *passed {
            // the words stand further up, where they were said to the crew
            let line = self.lang.open.theseus_to(&md::flat(text));
            out.push(Said::new(thread(), span(fit(&line, w), s.dim)));
        } else {
            let text = self.lang.open.you(text);
            self.block(out, span("●", s.base), &text, s.bold, w, s);
        }
        if crew {
            let note = self.lang.open.crew_deaf;
            out.push(Said::new(thread(), span(fit(note, w), s.dim)));
        }
        let (told, now) = match reply {
            Reply::Given {
                text,
                failed,
                stopped,
            } => {
                let end = match failed {
                    Some(why) => Some(self.lang.open.broke_off(&why.is(self.lang))),
                    None => stopped.then(|| self.lang.open.you_stopped.to_owned()),
                };
                (text.as_str(), end)
            }
            Reply::Open(_) | Reply::Waiting => {
                let ended = match reply {
                    Reply::Open(text) => text.as_str(),
                    _ => "",
                };
                match self.speaking.as_ref().filter(|_| self.answers_now(id)) {
                    Some(now) => {
                        let heard = now.text.trim();
                        let doing = match heard.is_empty() && ended.is_empty() {
                            true => self.lang.talk.thinking,
                            false => self.lang.talk.answering,
                        };
                        let line = format!("{} {doing}", self.oars());
                        let longer = heard.len() >= ended.len();
                        (if longer { heard } else { ended }, Some(line))
                    }
                    None => (ended, Some(self.lang.open.waits_answer.to_owned())),
                }
            }
        };
        if !told.is_empty() {
            match reply {
                Reply::Given { .. } => self.written(out, thread(), told, s.base, w, s),
                _ => self.being_written(out, thread(), told, s.base, w, s),
            }
        }
        if let Some(line) = now {
            self.block(out, thread(), &line, s.dim, w, s);
        }
        for o in offers {
            let how = match o.status {
                TaskStatus::Proposed => self.lang.open.offered,
                TaskStatus::Active => self.lang.open.you_started,
                _ => self.lang.open.has_ended,
            };
            let from = out.len();
            let line = format!("“{}” · {how}", o.title);
            self.block(out, span("◇", s.dim), &line, s.base, w, s);
            if o.status == TaskStatus::Proposed {
                self.agreed(out, &o.brief, w, s);
                if self.promises(o.task) {
                    self.block(out, thread(), self.lang.card.plans, s.base, w, s);
                }
                about(out, from, Choice::Start(o.task));
            }
        }
        for a in acts {
            if a.state == State::Open && !a.look {
                let from = out.len();
                for (i, o) in a.options.iter().enumerate() {
                    let knot = if i == 0 { span("◇", s.dim) } else { thread() };
                    let line = match a.options.len() {
                        1 => o.says.is(self.lang).to_owned(),
                        _ => format!("{}: {}", o.button.is(self.lang), o.says.is(self.lang)),
                    };
                    self.block(out, knot, &line, s.base, w, s);
                    if let Some(tells) = &o.tells {
                        self.agreed(out, &tells.brief, w, s);
                    }
                    self.block(out, thread(), o.note.is(self.lang).trim_end(), s.dim, w, s);
                }
                about(out, from, Choice::NotNow(a.id));
                continue;
            }
            let (which, how) = match &a.state {
                State::Open => (None, String::new()),
                State::Passed => (None, format!(" · {}", self.lang.card.passed)),
                State::Declined => (None, format!(" · {}", self.lang.card.you_said_not_now)),
                State::Chosen(n, came) => {
                    let came = match came {
                        Some(Ok(said)) if said.is_empty() => format!(" · {}", self.lang.card.done),
                        Some(Ok(said)) => format!(" · {}", said.is(self.lang)),
                        Some(Err(why)) => format!(" · ✗ {}", why.is(self.lang)),
                        None => format!(" · {}", self.lang.open.you_chose),
                    };
                    (Some(*n), came)
                }
            };
            let of = match which.and_then(|n| a.options.get(n)) {
                Some(o) => std::slice::from_ref(o),
                None => a.options.as_slice(),
            };
            let says: Vec<&str> = of.iter().map(|o| o.says.is(self.lang)).collect();
            let line = format!("{}{how}", says.join(" / "));
            self.block(out, span("◇", s.dim), &line, s.base, w, s);
            for tells in of.iter().filter_map(|o| o.tells.as_ref()) {
                self.agreed(out, &tells.brief, w, s);
            }
        }
    }

    /// Whether the answer being given is the one to the message `id`.
    fn answers_now(&self, id: i64) -> bool {
        let next = self.snap.talk.lines.iter().find(|l| still_answers(&l.what));
        next.is_some_and(|l| l.id == id)
    }

    /// A question that has its answer. One that waits stands at the end of the page.
    fn asked_rows(&self, out: &mut Vec<Said>, p: PetitionId, w: usize, s: Sty) {
        let Some(p) = self.snap.petition(p) else {
            return;
        };
        if p.open {
            return;
        }
        out.push(bare(s));
        self.written(
            out,
            span("│", s.dim),
            p.question.is(self.lang),
            s.base,
            w,
            s,
        );
        match &p.answer {
            Some(answer) => {
                let answer = self.lang.story.answered(answer);
                self.block(out, span("●", s.base), &answer, s.bold, w, s);
            }
            None => {
                let line = self.lang.open.stopped_first;
                out.push(Said::new(span("│", s.dim), span(line, s.dim)));
            }
        }
    }

    /// A part of the work, which opens as the work itself did.
    fn part_row(&self, part: TaskId, w: usize, s: Sty) -> Said {
        let word = self
            .part_stands(part)
            .map_or(String::new(), |(_, word)| word);
        let word = fit(&word, w / 2);
        let title = (self.snap.task(part)).map_or("", |t| t.called(self.lang));
        let room = w.saturating_sub(8 + width(&word) + 2);
        let title = fit(title, room);
        let gap = " ".repeat(room - width(&title) + 2);
        let row = vec![
            span(self.lang.open.part, s.dim),
            span(title, s.base),
            span(format!("{gap}{word}"), s.dim),
        ];
        Said::new(span("◇", s.dim), row)
    }

    /// What was agreed about it.
    fn told_its_crew(&self, out: &mut Vec<Said>, session: &Session, w: usize, s: Sty) {
        self.agreed(out, &session.agreed.brief, w, s);
        for line in &session.agreed.planned {
            let line = self.lang.open.adds(&line);
            self.block(out, span("│", s.dim), &line, s.base, w, s);
        }
    }

    /// What stands at the end of the page: what goes on now, and what it asks.
    fn session_end(&self, out: &mut Vec<Said>, session: &Session, w: usize, s: Sty) {
        let task = session.task;
        let Some(t) = self.snap.task(task) else {
            return;
        };
        let thread = || span("│", s.dim);
        out.push(bare(s));
        if t.status == TaskStatus::Proposed {
            // what starting it takes, whole and right above that button
            let from = out.len();
            if wrap(&t.title, w).len() > TITLE {
                self.block(out, thread(), &t.title, s.bold, w, s);
            }
            self.told_its_crew(out, session, w, s);
            if self.promises(task) {
                self.block(out, thread(), self.lang.card.plans, s.base, w, s);
            }
            if out.len() == from {
                let line = self.lang.open.only_title;
                self.block(out, thread(), line, s.dim, w, s);
            }
            about(out, from, Choice::Start(task));
        }
        if let Some(p) = self
            .asked_by(task)
            .first()
            .and_then(|p| self.snap.petition(*p))
        {
            let from = out.len();
            self.written(
                out,
                span("⚑", s.red),
                p.question.is(self.lang),
                s.bold,
                w,
                s,
            );
            // a button ends with its row
            for option in self.snap.options(p.id) {
                if width(option) > w.saturating_sub(2) {
                    self.block(out, thread(), &format!("• {option}"), s.base, w, s);
                }
            }
            // the words that wait to be sent are an answer to it
            let held = self.held.as_ref().is_some_and(|h| h.petition == p.id);
            let of = if held {
                Choice::Send
            } else {
                Choice::Other(p.id)
            };
            about(out, from, of);
        }
        let from = out.len();
        self.held_said(out, task, w, s);
        about(out, from, Choice::Send);
        if t.status == TaskStatus::Active {
            if let Some(parts) = self.parts_to_start().get(&task) {
                let from = out.len();
                for name in self.part_names(t, parts) {
                    self.block(out, thread(), &name, s.base, w, s);
                }
                about(out, from, Choice::Parts(task));
            }
            if self.stands(task) == Standing::Works {
                let doing = doing(session.now(), self.lang);
                let line = format!("{} {doing}", self.oars());
                out.push(Said::new(thread(), span(fit(&line, w), s.base)));
            }
        }
        if self.undone().contains(&task) && self.promises(task) {
            self.block(out, thread(), self.lang.card.plans, s.base, w, s);
        }
        if out.len() == 1 && session.entries.len() == 1 && t.status == TaskStatus::Active {
            let line = self.lang.open.nothing_done;
            out.push(Said::new(thread(), span(line, s.dim)));
        }
        if out.len() == 1 {
            out.clear();
        }
    }

    /// What came of the work, and the files it changed.
    fn result(&self, out: &mut Vec<Said>, session: &Session, w: usize, s: Sty) {
        let Some(t) = self.snap.task(session.task) else {
            return;
        };
        if t.status == TaskStatus::Active {
            return;
        }
        if let Some(report) = &session.report {
            out.push(bare(s));
            let knot = match t.status {
                TaskStatus::Failed if !t.was_stopped() => span("✗", s.red),
                _ => span("░", s.base),
            };
            self.written(out, knot, report.is(self.lang), s.base, w, s);
        }
        if let Some(changed) = &session.changed {
            out.push(bare(s));
            changed_brief(out, changed, w, s);
        }
    }

    /// The words that wait for a pick, when they are for a question of `task`.
    fn held_said(&self, out: &mut Vec<Said>, task: TaskId, w: usize, s: Sty) {
        let Some(h) = &self.held else { return };
        if self.snap.work_of(h.petition).is_some_and(|t| t.id == task) {
            let line = self.lang.open.held(&h.words);
            self.block(out, span("◇", s.red), &line, s.bold, w, s);
        }
    }
}

/// What a step is at now, and for how long once that says something.
fn doing(step: Option<&Step>, lang: Lang) -> String {
    match step.and_then(|s| s.now.as_ref()) {
        Some((what, since)) => match app::now() - since {
            secs if secs < 3 => what.is(lang).to_owned(),
            secs => format!("{} · {}", what.is(lang), lasted(secs, lang)),
        },
        None if step.is_some() => lang.step.at_work.into(),
        None => lang.open.thinks_next.into(),
    }
}

/// The files work changed, under its result.
pub(super) fn changed_brief(out: &mut Vec<Said>, changed: &Brief, w: usize, s: Sty) {
    for (name, note) in &changed.files {
        let note = note.is(s.lang);
        let room = w.saturating_sub(width(note) + 2);
        let name = fit(name, room.max(8));
        let spans = vec![span(name, s.base), span(format!("  {note}"), s.dim)];
        out.push(Said::new(span("│", s.dim), spans));
    }
    for text in &changed.more {
        for row in wrap(text.is(s.lang), w) {
            out.push(Said::new(span("│", s.dim), span(row, s.dim)));
        }
    }
}

/// `40 s`, `4 min`, `3h 05m`.
pub(super) fn lasted(secs: i64, lang: Lang) -> String {
    match secs.max(0) {
        s if s < 60 => lang.time.seconds(&s),
        s if s < 3600 => lang.time.minutes(&(s / 60)),
        s => elapsed(s, lang),
    }
}
