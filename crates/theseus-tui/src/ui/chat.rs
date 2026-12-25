//! The conversation and the box it is typed in. The box is on every screen, in the same column,
//! and always takes letters. A thread runs down the conversation's margin and ends in the box; on
//! the opening screen it comes from the ship. The thread is red there, where the first message
//! is what to do next, and dim once the talk is under way.

use std::num::NonZeroU16;
use std::time::Instant;

use ratatui::buffer::CellDiffOption;
use ratatui::widgets::Widget;
use ratatui_image::Image;
use ratatui_image::sliced::{SignedPosition, SlicedImage, SlicedProtocol};

use super::md::{self, Link};
use super::*;
use theseus_ledger::TaskStatus;

use crate::app::{CAST_OFF, EXAMPLES, OPENING};
use crate::pictures::Shown;
use crate::talk::{Offer, Reply, What};

/// Widest the conversation gets: longer lines are hard to read.
const COLUMN: u16 = 88;
/// Most rows of a long message the box shows at once.
const BOX_ROWS: usize = 4;
/// Rows of the opening scene: below the least it is not drawn.
const SCENE: (u16, u16) = (8, 22);

/// The column the box and the conversation share.
pub(super) fn column(area: Rect) -> Rect {
    let w = COLUMN.min(area.width.saturating_sub(4));
    Rect {
        x: area.x + (area.width - w) / 2,
        width: w,
        ..area
    }
}

/// How far an animation of length `of` that began at `at` has come, 0 to 1, easing out.
fn eased(at: Instant, of: std::time::Duration) -> f64 {
    let k = (at.elapsed().as_secs_f64() / of.as_secs_f64()).min(1.0);
    1.0 - (1.0 - k).powi(3)
}

/// The rows of `input` as the box shows them, `max` columns wide, and where the cursor is among
/// them. Rows break anywhere: what is typed is shown as it is.
fn typed(input: &str, cursor: usize, max: usize) -> (Vec<String>, (usize, usize)) {
    let mut rows = vec![String::new()];
    let (mut w, mut at) = (0, (0, 0));
    for (i, ch) in input.chars().enumerate() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > max {
            rows.push(String::new());
            w = 0;
        }
        if i == cursor {
            at = (rows.len() - 1, w);
        }
        if let Some(row) = rows.last_mut() {
            row.push(ch);
        }
        w += cw;
    }
    if cursor >= input.chars().count() {
        if w >= max {
            rows.push(String::new());
            w = 0;
        }
        at = (rows.len() - 1, w);
    }
    // the rows around the cursor, the last ones when it is at the end
    let top = (at.0 + 1).saturating_sub(BOX_ROWS);
    let shown = rows.into_iter().skip(top).take(BOX_ROWS).collect();
    (shown, (at.0 - top, at.1))
}

/// How many rows `text` takes in the box, without its frame.
pub(super) fn box_rows(text: &str, cursor: usize, area: Rect) -> u16 {
    let max = usize::from(column(area).width.saturating_sub(6)).max(1);
    typed(text, cursor, max).0.len() as u16
}

/// What a box shows: its title and frame, the mark before the line, the line (or, while that is
/// empty, a hint), and what stands on the lower edge.
pub(super) struct Field<'a> {
    pub title: &'a str,
    pub frame: Style,
    /// The upper left corner: a thread comes down into it, or not.
    pub joined: bool,
    pub lead: Style,
    pub text: &'a str,
    pub cursor: usize,
    pub hint: &'a str,
    pub foot: Line<'static>,
}

/// One row of the conversation: what hangs on the thread, and what was said.
pub(super) struct Said {
    pub knot: Span<'static>,
    pub line: Line<'static>,
    /// It holds the choice under the cursor.
    picked: bool,
    links: Vec<Link>,
    /// The picture it is a row of, which of them it is, and the column the picture begins at.
    picture: Option<(Rc<SlicedProtocol>, u16, u16)>,
}

impl Said {
    pub fn new(knot: Span<'static>, line: impl Into<Line<'static>>) -> Said {
        Said {
            knot,
            line: line.into(),
            picked: false,
            links: Vec::new(),
            picture: None,
        }
    }
}

/// A bare stretch of thread.
fn bare(s: Sty) -> Said {
    Said::new(span("│", s.dim), Line::default())
}

/// `text` wrapped, its first row hung on `knot`.
fn block(out: &mut Vec<Said>, knot: Span<'static>, text: &str, style: Style, w: usize, s: Sty) {
    for (i, part) in wrap(text, w).into_iter().enumerate() {
        let knot = if i == 0 {
            knot.clone()
        } else {
            span("│", s.dim)
        };
        out.push(Said::new(knot, span(part, style)));
    }
}

/// Lets the terminal open what the `cols` cells from `(x, y)` lead to. Each cell carries the
/// whole address, because only the cells that change are sent.
fn lead_to(buf: &mut Buffer, (x, y): (u16, u16), cols: u16, to: &str) {
    let mut at = x;
    while at < (x + cols).min(buf.area.right()) {
        let Some(cell) = buf.cell_mut((at, y)) else {
            return;
        };
        let w = (width(cell.symbol()) as u16).max(1);
        let symbol = format!("\x1b]8;;{to}\x1b\\{}\x1b]8;;\x1b\\", cell.symbol());
        cell.set_symbol(&symbol);
        if let Some(w) = NonZeroU16::new(w) {
            cell.set_diff_option(CellDiffOption::ForcedWidth(w));
        }
        at += w;
    }
}

impl Tui {
    /// What Theseus or its crew wrote, as Markdown, its first row hung on `knot`.
    fn written(
        &self,
        out: &mut Vec<Said>,
        knot: Span<'static>,
        text: &str,
        base: Style,
        w: usize,
        s: Sty,
    ) {
        let key = (text.to_owned(), base, w, self.palette.name);
        let known = self.laid.borrow().get(&key).cloned();
        let rows = known.unwrap_or_else(|| {
            let rows = Rc::new(md::rows(text, base, w, s));
            let mut laid = self.laid.borrow_mut();
            if laid.len() >= LAID {
                laid.clear();
            }
            laid.insert(key, rows.clone());
            rows
        });
        let from = out.len();
        for row in rows.iter() {
            match row {
                md::Row::Text(line, links) => out.push(Said {
                    links: links.clone(),
                    ..Said::new(span("│", s.dim), line.clone())
                }),
                md::Row::Picture { lead, src, alt } => self.picture(out, lead, src, alt, w, s),
            }
        }
        if let Some(first) = out.get_mut(from) {
            first.knot = knot;
        }
    }

    /// A picture and, under it, what it shows; or why it is not there.
    fn picture(
        &self,
        out: &mut Vec<Said>,
        lead: &[Span<'static>],
        src: &str,
        alt: &str,
        w: usize,
        s: Sty,
    ) {
        let used: usize = lead.iter().map(|l| width(&l.content)).sum();
        let room = w.saturating_sub(used);
        let mut lead = lead.to_vec();
        // a list's mark stands beside the first row only
        let mut hang = |line: Line<'static>| {
            let mut spans = lead.clone();
            spans.extend(line.spans);
            for l in &mut lead {
                if l.content != "┆ " {
                    l.content = " ".repeat(width(&l.content)).into();
                }
            }
            Said::new(span("│", s.dim), spans)
        };
        let web = src.contains("://") && !src.starts_with("file://");
        let shown = match web {
            true => Shown::Not("on the web".into()),
            false => {
                let file = md::file(src);
                self.pictures.show(&file, room as u16, self.look())
            }
        };
        match shown {
            Shown::Not(why) => {
                let text = format!("{} · {why}", md::named(alt, src));
                let mut said = hang(span(fit(&text, room), s.dim).into());
                if let Some(to) = md::address(src) {
                    let cols = width(&text).min(room) as u16;
                    said.links.push((used as u16, cols, to));
                }
                out.push(said);
                return;
            }
            Shown::Waiting(rows) => {
                out.push(hang(span("drawing…", s.dim).into()));
                out.extend((1..rows).map(|_| hang(Line::default())));
            }
            Shown::Ink(rows) => out.extend(rows.iter().map(|r| hang(r.clone()))),
            Shown::Pixels(p) => out.extend((0..p.size().height).map(|i| Said {
                picture: Some((p.clone(), i, used as u16)),
                ..hang(Line::default())
            })),
        }
        if !alt.trim().is_empty() {
            out.push(hang(span(fit(alt.trim(), room), s.dim).into()));
        }
    }

    /// How many rows the box takes, its frame included.
    pub(super) fn box_height(&self, area: Rect) -> u16 {
        let line = &self.console.line;
        box_rows(&line.text, line.cursor, area) + 2
    }

    /// The opening screen: the ship, a thread from it to the box, a greeting, and what a first
    /// message can be. On a small terminal the ship gives way first. Returns the cursor.
    pub(super) fn home(&mut self, buf: &mut Buffer, area: Rect, s: Sty) -> Position {
        let col = column(area);
        let bh = self.box_height(area);
        let room = area.height - 1;
        let greeting = self.greeting(usize::from(col.width.saturating_sub(4)), s);
        let lines = greeting.len() as u16;
        // the turn of the thread, the greeting, a box of one row, the examples
        let rest = 2 + lines + 1 + 3 + 1 + EXAMPLES.len() as u16;
        let art = room.saturating_sub(rest).min(SCENE.1);
        let drawn = art >= SCENE.0 && area.width >= 60;
        let greet = if drawn {
            let above = (room - rest - art) / 2;
            let sky = Rect {
                height: above + art,
                ..area
            };
            let (x, y) = self.scene(buf, sky, art);
            let turn = sky.y + sky.height;
            self.chat.home_sky = sky.height;
            self.thread(buf, (x, y), turn, (col.x, turn + 3 + lines), s);
            turn + 2
        } else {
            self.chat.home_sky = 0;
            area.y + room.saturating_sub(rest - 2) / 2
        };
        let text = Rect {
            x: col.x + 3,
            y: greet,
            width: col.width.saturating_sub(4),
            height: lines,
        };
        for (dy, line) in (0..).zip(&greeting) {
            put(buf, text, dy, line);
        }
        if let Some(wrong) = self.trouble(s) {
            put(buf, Rect { height: 1, ..area }, 0, &wrong);
        }
        let top = greet + lines + 1;
        self.chat.home_box = top - area.y;
        let cursor = self.talk_box(
            buf,
            Rect {
                y: top,
                height: bh,
                ..col
            },
            drawn,
            s,
        );
        if self.console.line.text.is_empty() {
            for (i, text) in EXAMPLES.iter().enumerate() {
                let y = top + bh + 1 + i as u16;
                if y >= area.y + room {
                    break;
                }
                let (lead, style) = if self.example == Some(i) {
                    ("› ", s.bold)
                } else {
                    ("  ", s.dim)
                };
                let line = Line::from(vec![span(lead, s.red), span(*text, style)]);
                put(
                    buf,
                    Rect {
                        x: col.x + 2,
                        y,
                        width: col.width.saturating_sub(2),
                        height: 1,
                    },
                    0,
                    &line,
                );
            }
        }
        cursor
    }

    /// What Theseus says first: what a message does, or what must happen before one can be
    /// answered, and what waits for the sovereign.
    fn greeting(&self, w: usize, s: Sty) -> Vec<Line<'static>> {
        let hello = match &self.project {
            Some(name) => format!("I'm Theseus. What shall we work on in {name}?"),
            None => "I'm Theseus. What shall we work on?".to_owned(),
        };
        let mut out = vec![Line::from(span(hello, s.bold))];
        if let Some(why) = self.blocked() {
            let why = wrap(&format!("✗ {why}"), w);
            out.extend(why.into_iter().take(3).map(|l| Line::from(span(l, s.red))));
        }
        let open = self.snap.open_petitions().count();
        if open > 0 {
            out.push(Line::from(vec![
                span(format!("⚑ {open} {}", needs(open)), s.red),
                span(" · F4 opens the Deck, where you answer", s.dim),
            ]));
        } else if let Some(why) = &self.adrift {
            out.push(Line::from(span(fit(why, w), s.red)));
        } else if self.is_blank() {
            // the questions need no model, only the start does
            out.push(Line::from(span(
                "Tell me your first goal. I ask a few short questions, then start.",
                s.dim,
            )));
        }
        if out.len() == 1 {
            out.push(Line::from(span(
                "Ask me anything, or say what you want done. Work starts when you say so.",
                s.dim,
            )));
        }
        out
    }

    /// The ship, dimmer than the box so that the box is what the eye lands on.
    fn scene(&self, buf: &mut Buffer, sky: Rect, rows: u16) -> (u16, u16) {
        let ink = self.ink();
        let quiet = Ink {
            ink: ink.dim,
            ..ink
        };
        art::scene(buf, sky, rows, self.renderer, self.t(), quiet)
    }

    /// The thread from under the hull at `from`, along the row `turn`, down to the box's corner
    /// at `to`. While the TUI opens, only as far as it has run.
    fn thread(&self, buf: &mut Buffer, from: (u16, u16), turn: u16, to: (u16, u16), s: Sty) {
        let down = (from.1..turn).map(|y| (from.0, y, '│'));
        let along = (to.0 + 1..from.0).rev().map(|x| (x, turn, '─'));
        let path: Vec<(u16, u16, char)> = down
            .chain([(from.0, turn, '╯')])
            .chain(along)
            .chain([(to.0, turn, '╭')])
            .chain((turn + 1..to.1).map(|y| (to.0, y, '│')))
            .collect();
        let run = self.opening.map_or(1.0, |at| eased(at, OPENING));
        let n = (path.len() as f64 * run).round() as usize;
        for (x, y, ch) in path.into_iter().take(n) {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_char(ch).set_style(s.red);
            }
        }
    }

    /// The conversation above the box, newest at the bottom, and the box. When the first message
    /// goes out, the ship sails off over the top as the box settles. Returns the cursor.
    pub(super) fn conversation(
        &mut self,
        buf: &mut Buffer,
        body: Rect,
        bh: u16,
        s: Sty,
    ) -> Position {
        let area = buf.area;
        let col = column(area);
        let low = body.y + body.height;
        let mut top = low;
        let gone = self.cast_off.map_or(1.0, |at| eased(at, CAST_OFF));
        if gone < 1.0 {
            let from = f64::from(self.chat.home_box);
            top = (from + (f64::from(low) - from) * gone).round() as u16;
            top = top.clamp(body.y, low);
            self.sail_off(buf, body, gone);
        } else {
            self.cast_off = None;
        }
        let mut rows = self.said(usize::from(col.width.saturating_sub(4)), s);
        let open = self.first_goal_rows(usize::from(col.width.saturating_sub(4)), s);
        let sky = if gone < 1.0 {
            0
        } else {
            self.globe(buf, body, open.len(), s)
        };
        rows.extend(open);
        let body = Rect {
            y: body.y + sky,
            height: body.height - sky,
            ..body
        };
        let height = usize::from(top - body.y);
        let last = rows.len().saturating_sub(height);
        let mut at = self.chat.top.unwrap_or(last).min(last);
        if std::mem::take(&mut self.chat.reveal)
            && let Some(picked) = rows.iter().position(|r| r.picked)
        {
            // the choice, with the row or two that say what it is about
            if picked < at + 2 || picked >= at + height {
                at = picked.saturating_sub(height / 2).min(last);
                self.chat.top = (at < last).then_some(at);
            }
        }
        self.chat.at = at;
        self.chat.rows = rows.len();
        self.chat.height = height;
        let shown = rows.len().min(height);
        let first = top - shown as u16;
        if sky > 0 {
            for y in body.y..first {
                buf.set_span(col.x, y, &span("│", s.dim), 1);
            }
        }
        for (i, said) in rows.iter().skip(at).take(shown).enumerate() {
            let y = first + i as u16;
            buf.set_string(col.x, y, " ".repeat(usize::from(col.width)), s.base);
            buf.set_span(col.x, y, &said.knot, 1);
            let line = Rect {
                x: col.x + 3,
                y,
                width: col.width.saturating_sub(4),
                height: 1,
            };
            put(buf, line, 0, &said.line);
            for (from, cols, to) in &said.links {
                lead_to(buf, (line.x + from, y), *cols, to);
            }
        }
        // What is written over a picture would stay on it, so it ends above the list of commands
        // and above the count of rows below.
        let over = self.commands().len().max(usize::from(at < last));
        let free = shown.saturating_sub(over);
        self.draw_pictures(buf, &rows[at..at + shown][..free], (col.x + 3, first));
        if at < last {
            let more = Line::from(vec![
                span(format!(" ↓ {} more · ", last - at), s.dim),
                span("End", s.bold),
                span(" latest ", s.dim),
            ]);
            let w = more.width() as u16;
            buf.set_line(col.x + col.width.saturating_sub(w), top - 1, &more, w);
        }
        self.talk_box(
            buf,
            Rect {
                y: top,
                height: bh,
                ..col
            },
            shown > 0,
            s,
        )
    }

    /// Draws the pictures among `rows`, the first of which is at `(x, y)`: of each, the part
    /// that is in sight.
    fn draw_pictures(&self, buf: &mut Buffer, rows: &[Said], (x, y): (u16, u16)) {
        let mut i = 0;
        while i < rows.len() {
            let Some((picture, skip, from)) = &rows[i].picture else {
                i += 1;
                continue;
            };
            let left = usize::from(picture.size().height - skip);
            let n = left.min(rows.len() - i) as u16;
            let area = Rect {
                x: x + from,
                y: y + i as u16,
                width: picture.size().width,
                height: n,
            };
            match picture.as_ref() {
                // one picture for each row
                SlicedProtocol::Sliced(slices) => {
                    let rows = slices.iter().skip(usize::from(*skip)).take(usize::from(n));
                    for (dy, slice) in (0..).zip(rows) {
                        let row = Rect {
                            y: area.y + dy,
                            height: 1,
                            ..area
                        };
                        Image::new(slice).render(row, buf);
                    }
                }
                whole => {
                    let up = SignedPosition::from((0, -(*skip as i16)));
                    SlicedImage::new(whole, up).render(area, buf);
                }
            }
            i += usize::from(n);
        }
    }

    /// The opening scene, moved up by how far the ship is gone.
    fn sail_off(&self, buf: &mut Buffer, body: Rect, gone: f64) {
        let area = buf.area;
        let rows = SCENE.1.min(self.chat.home_sky);
        if rows < SCENE.0 || area.width < 60 {
            return;
        }
        let sky = Rect {
            height: self.chat.home_sky,
            ..area
        };
        let mut scene = Buffer::empty(sky);
        self.scene(&mut scene, sky, rows);
        let up = (f64::from(sky.height) * gone).round() as u16;
        for y in (sky.y + up).max(body.y + up)..sky.y + sky.height {
            for x in sky.x..sky.x + sky.width {
                buf[(x, y - up)] = scene[(x, y)].clone();
            }
        }
    }

    /// The conversation as rows on the thread: what was said and answered, the work offered with
    /// its choices, what the engine said beside it, and the petitions that wait. It always ends
    /// on a bare stretch of thread, which joins it to the box.
    fn said(&self, w: usize, s: Sty) -> Vec<Said> {
        let mut out = Vec::new();
        let mut goal = self.first_goal.as_ref().map(|f| (f.since, f.after));
        let asides = &self.console.asides;
        let mut told = 0;
        let mut aside = |out: &mut Vec<Said>, before: i64| {
            loop {
                // the first goal, where it was talked over
                if goal.is_some_and(|(since, after)| since == told && after < before) {
                    goal = None;
                    out.extend(self.first_goal_told(w, s));
                }
                let Some(a) = asides.get(told).filter(|a| a.after < before) else {
                    break;
                };
                let (knot, style) = match a.who {
                    Speaker::You => (span("●", s.base), s.bold),
                    Speaker::Theseus => (span("│", s.dim), s.base),
                    Speaker::Refused => (span("✗", s.red), s.red),
                };
                block(out, knot, &a.text, style, w, s);
                out.push(bare(s));
                told += 1;
            }
        };
        // the answer being given belongs to the first message without one
        let mut speaking = self.speaking.as_ref();
        for line in &self.snap.talk.lines {
            aside(&mut out, line.id);
            match &line.what {
                What::Said {
                    text,
                    about,
                    reply,
                    offers,
                } => {
                    block(&mut out, span("●", s.base), text, s.bold, w, s);
                    if let Some((p, question)) = about {
                        let text = format!("about {p}: {question}");
                        out.push(Said::new(span("│", s.dim), span(fit(&text, w), s.dim)));
                    }
                    out.push(bare(s));
                    match reply {
                        Reply::Given { text, failed } => {
                            if !text.is_empty() {
                                self.written(&mut out, span("│", s.dim), text, s.base, w, s);
                                out.push(bare(s));
                            }
                            if let Some(why) = failed {
                                let why = format!("No answer: {why}");
                                block(&mut out, span("✗", s.red), &why, s.red, w, s);
                                out.push(bare(s));
                            }
                        }
                        Reply::Open(_) | Reply::Waiting if speaking.is_some() => {
                            let now = speaking.take();
                            // the ledger has whole turns, the engine what it says right now
                            let heard = now.map_or("", |n| n.text.trim());
                            let text = match reply {
                                Reply::Open(ended) if ended.len() > heard.len() => ended,
                                _ => heard,
                            };
                            if !text.is_empty() {
                                self.written(&mut out, span("│", s.dim), text, s.base, w, s);
                            }
                            let doing = if now.is_some_and(|n| n.looking) {
                                "looking it up"
                            } else if text.is_empty() {
                                "thinking"
                            } else {
                                "answering"
                            };
                            let line = format!("{} {doing}", self.oars());
                            out.push(Said::new(span("│", s.dim), span(line, s.dim)));
                            out.push(bare(s));
                        }
                        Reply::Open(text) => {
                            self.written(&mut out, span("│", s.dim), text, s.base, w, s);
                            let line = "not finished · it goes on when Theseus next answers";
                            out.push(Said::new(span("│", s.dim), span(line, s.dim)));
                            out.push(bare(s));
                        }
                        Reply::Waiting => {
                            let line = "waits its turn";
                            out.push(Said::new(span("│", s.dim), span(line, s.dim)));
                            out.push(bare(s));
                        }
                    }
                    for o in offers {
                        self.offer(&mut out, o, w, s);
                        out.push(bare(s));
                    }
                }
                What::Ended {
                    task,
                    title,
                    status,
                    stopped,
                    report,
                } => {
                    let (knot, style) = match status {
                        TaskStatus::Done => (span("░", s.base), s.base),
                        _ if *stopped => (span("■", s.dim), s.base),
                        _ => (span("✗", s.red), s.red),
                    };
                    let head = match stopped {
                        true => format!("{title} · stopped"),
                        false => format!("{title} · {status}"),
                    };
                    block(&mut out, knot, &head, style.patch(s.bold), w, s);
                    if *stopped {
                        let line = "You stopped it. What it had done stays.";
                        block(&mut out, span("│", s.dim), line, s.base, w, s);
                    } else if let Some(report) = report {
                        self.written(&mut out, span("│", s.dim), report, s.base, w, s);
                    }
                    let why = format!("/why {task} shows what it was for");
                    out.push(Said::new(span("│", s.dim), span(why, s.dim)));
                    out.push(bare(s));
                }
            }
        }
        aside(&mut out, i64::MAX);
        for p in self.snap.open_petitions() {
            self.written(&mut out, span("⚑", s.red), &p.question, s.bold, w, s);
            let choices = [
                (Choice::Answer(p.id), "Answer"),
                (Choice::Discuss(p.id), "Talk it over"),
            ];
            out.push(self.choice_row(&choices, s));
            out.push(bare(s));
        }
        out
    }

    /// A Task Theseus offered: what it is, what it serves, and where it stands.
    fn offer(&self, out: &mut Vec<Said>, o: &Offer, w: usize, s: Sty) {
        let knot = match o.status {
            TaskStatus::Proposed => span("◇", s.red),
            TaskStatus::Active => span("◆", s.base),
            _ => span("◆", s.dim),
        };
        block(out, knot, &o.title, s.bold, w, s);
        let goal = self
            .bundle
            .read(&o.serves)
            .map_or(o.serves.as_str(), why::title);
        let mut about = format!("{} · serves {goal}", o.task);
        if let Some(role) = &o.role {
            about.push_str(&format!(" · for the {role}"));
        }
        if o.put_off {
            about.push_str(" · you said not yet");
        }
        out.push(Said::new(span("│", s.dim), span(fit(&about, w), s.dim)));
        match o.status {
            TaskStatus::Proposed => {
                let mut choices = vec![(Choice::Start(o.task), "Start it")];
                if !o.put_off {
                    choices.push((Choice::Later(o.task), "Not yet"));
                }
                out.push(self.choice_row(&choices, s));
            }
            TaskStatus::Active => {
                // a petition of its crew is what it waits for
                let asks = self
                    .snap
                    .open_petitions()
                    .any(|p| self.snap.exec_task.get(&p.execution) == Some(&o.task));
                let line = if o.stopped {
                    "stopping".to_owned()
                } else if asks {
                    "waits for your answer".to_owned()
                } else {
                    let planks = "█".repeat(o.steps.min(24));
                    let steps = if o.steps == 1 { "step" } else { "steps" };
                    format!("{} at work · {} {steps} {planks}", self.oars(), o.steps)
                };
                out.push(Said::new(span("│", s.dim), span(line, s.base)));
                if !o.stopped {
                    out.push(self.choice_row(&[(Choice::Stop(o.task), "Stop it")], s));
                }
            }
            _ if o.stopped => out.push(Said::new(
                span("│", s.dim),
                span("stopped · see below", s.dim),
            )),
            status => out.push(Said::new(
                span("│", s.dim),
                span(format!("{status} · its report is below"), s.dim),
            )),
        }
    }

    /// A row of choices, the one under the cursor reversed. One that can no longer be chosen
    /// here says how else it can.
    fn choice_row(&self, choices: &[(Choice, &'static str)], s: Sty) -> Said {
        let live = self.choices();
        let mut spans = Vec::new();
        let mut picked = false;
        for (choice, word) in choices {
            if !live.contains(choice) {
                if let Choice::Start(task) = choice {
                    spans.push(span(format!("/start {task} starts it"), s.dim));
                }
                continue;
            }
            let here = self.chat.pick == Some(*choice);
            picked |= here;
            let style = if here {
                self.cursor(s)
            } else {
                s.base.patch(s.chosen)
            };
            spans.push(span(format!(" {word} "), style));
            spans.push(span("  ", s.base));
        }
        Said {
            picked,
            ..Said::new(span("│", s.dim), spans)
        }
    }

    /// The box: a heavy frame, a title that says what it is for, and what is typed. `joined`:
    /// a thread comes down into its corner. Returns the cursor.
    pub(super) fn talk_box(&self, buf: &mut Buffer, area: Rect, joined: bool, s: Sty) -> Position {
        let c = &self.console;
        let (title, frame) = match c.prompt {
            Prompt::Say => (" Talk to Theseus ".to_owned(), s.bold),
            Prompt::Discuss(p) => (format!(" Talk {p} over "), s.bold),
            Prompt::Answer(p) => (format!(" ⚑ Your answer to {p} "), s.red),
            Prompt::Change(line) => (format!(" {} ", crate::genesis::label(line)), s.bold),
            Prompt::Correct(e) => {
                let log = &self.snap.log;
                let when = log
                    .iter()
                    .find(|x| x.id == e)
                    .map_or_else(|| e.to_string(), |x| x.time().to_owned());
                (format!(" Correct the entry of {when} "), s.red)
            }
        };
        let mut hint = match c.prompt {
            Prompt::Say if self.at_home() => "Type here".to_owned(),
            Prompt::Say if self.first_goal_hint().is_some() => {
                self.first_goal_hint().unwrap_or_default().to_owned()
            }
            Prompt::Say if self.blocked().is_some() => {
                "No model can answer yet · /models connects one".to_owned()
            }
            Prompt::Say => "Type a message, or / for commands".to_owned(),
            Prompt::Discuss(_) => "Ask about it, or say what you think".to_owned(),
            Prompt::Answer(_) => "Type your answer".to_owned(),
            Prompt::Change(_) => "Type the new wording".to_owned(),
            Prompt::Correct(_) => "What should it say?".to_owned(),
        };
        let aside = self.drafts.keys().filter(|p| **p != Prompt::Say).count();
        if aside > 0 && c.prompt == Prompt::Say {
            let what = if aside == 1 { "draft" } else { "drafts" };
            hint.push_str(&format!(" · {aside} {what} set aside"));
        }
        let act = self.at_home() || c.prompt != Prompt::Say;
        let field = Field {
            title: &title,
            frame,
            joined,
            lead: if act { s.red } else { s.base },
            text: &c.line.text,
            cursor: c.line.cursor,
            hint: &hint,
            foot: self.standing(usize::from(area.width), s),
        };
        let at = self.field(buf, area, &field, s);
        self.command_list(buf, area, s);
        at
    }

    /// Draws a box; returns the cursor.
    pub(super) fn field(&self, buf: &mut Buffer, area: Rect, field: &Field, s: Sty) -> Position {
        let w = usize::from(area.width);
        let panel = |st: Style| st.bg(self.ink().surface);
        let (frame, base, dim) = (panel(field.frame), panel(s.base), panel(s.dim));
        buf.set_style(area, base);
        for y in area.y..area.y + area.height {
            buf.set_string(area.x, y, " ".repeat(w), base);
        }
        let title = fit(field.title, w.saturating_sub(4));
        let corner = if field.joined { '┢' } else { '┏' };
        let fill = "━".repeat(w.saturating_sub(3 + width(&title)));
        buf.set_string(area.x, area.y, format!("{corner}━{title}{fill}┓"), frame);
        let end = area.y + area.height - 1;
        let foot = "━".repeat(w.saturating_sub(2));
        buf.set_string(area.x, end, format!("┗{foot}┛"), frame);
        let foot = field.foot.width().min(w.saturating_sub(4)) as u16;
        let x = area.x + area.width - 2 - foot;
        let foot_line = field
            .foot
            .clone()
            .patch_style(Style::new().bg(self.ink().surface));
        buf.set_line(x, end, &foot_line, foot);
        for y in area.y + 1..end {
            buf.set_string(area.x, y, "┃", frame);
            buf.set_string(area.x + area.width - 1, y, "┃", frame);
        }
        buf.set_string(area.x + 2, area.y + 1, "›", panel(field.lead));
        let room = w.saturating_sub(6).max(1);
        let (rows, (cy, cx)) = typed(field.text, field.cursor, room);
        for (i, row) in rows.iter().enumerate() {
            buf.set_stringn(area.x + 4, area.y + 1 + i as u16, row, room, base);
        }
        if field.text.is_empty() {
            // one column in, so that the cursor does not sit on the first letter
            let room = room.saturating_sub(1);
            buf.set_stringn(area.x + 5, area.y + 1, fit(field.hint, room), room, dim);
        }
        Position {
            x: area.x + 4 + cx as u16,
            y: area.y + 1 + cy as u16,
        }
    }

    /// The commands that match what is typed, on top of the box.
    fn command_list(&self, buf: &mut Buffer, below: Rect, s: Sty) {
        let list = self.commands();
        let h = list.len().min(usize::from(below.y - buf.area.y));
        if h == 0 {
            return;
        }
        let at = self.command.min(list.len() - 1);
        let skip = (at + 1).saturating_sub(h);
        let names = list.iter().map(|(n, _)| width(n)).max().unwrap_or(0) + 2;
        for (i, (name, what)) in list.iter().enumerate().skip(skip).take(h) {
            let y = below.y - h as u16 + (i - skip) as u16;
            let (name_st, what_st) = if i == at {
                (s.sel.add_modifier(Modifier::BOLD), s.sel)
            } else {
                let bg = self.ink().surface;
                (s.bold.bg(bg), s.dim.bg(bg))
            };
            let w = usize::from(below.width);
            let line = format!("  {}{what}", cell(name, names));
            buf.set_string(below.x, y, cell(&line, w), what_st);
            buf.set_stringn(below.x + 2, y, name, w.saturating_sub(2), name_st);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_breaks_rows_and_keeps_the_cursor_in_sight() {
        assert_eq!(typed("", 0, 5), (vec![String::new()], (0, 0)));
        let (rows, at) = typed("abcdefg", 7, 5);
        assert_eq!(rows, ["abcde", "fg"]);
        assert_eq!(at, (1, 2));
        // a full row puts the cursor on the next
        assert_eq!(typed("abcde", 5, 5).1, (1, 0));
        // wide characters take two columns and never straddle the edge (non-ASCII on purpose)
        let (rows, at) = typed("ab한글", 3, 5);
        assert_eq!(rows, ["ab한", "글"]);
        assert_eq!(at, (1, 0));
        // a long message shows the rows around the cursor
        let long = "x".repeat(50);
        let (rows, at) = typed(&long, 50, 5);
        assert_eq!((rows.len(), at), (BOX_ROWS, (BOX_ROWS - 1, 0)));
        assert_eq!(typed(&long, 0, 5).1, (0, 0));
    }
}
