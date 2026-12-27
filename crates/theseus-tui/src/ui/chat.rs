//! The conversation and the box it is typed in. The box is on every screen, in the same column,
//! and always takes letters. A thread runs down the conversation's margin and ends in the box; on
//! the opening screen it comes from the ship. The thread is red there, where the first message
//! is what to do next, and dim once the talk is under way.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::num::NonZeroU16;
use std::rc::Rc;
use std::time::Instant;

use ratatui::buffer::CellDiffOption;
use ratatui::widgets::Widget;
use ratatui_image::Image;
use ratatui_image::sliced::{SignedPosition, SlicedImage, SlicedProtocol};

use super::md::{self, Link};
use super::*;

use theseus_lang::Phrase;
use theseus_ledger::{Attachment, Brief, Mode, OfferId, Part, TaskId, TaskStatus};
use unicode_segmentation::UnicodeSegmentation;

use super::question::rows_of;
use crate::app::CAST_OFF;
use crate::attach::{is_tag, spaced};
use crate::connect::Typed;
use crate::mode;
use crate::pictures::Shown;
use crate::sea::{Standing, again_word};
use crate::talk::{Offer, Reply, What};

/// The parts a card gives a row each.
const LISTED: usize = 5;
/// Widest the conversation gets: longer lines are hard to read.
pub(super) const COLUMN: u16 = 88;
/// Most rows of a long message the box shows at once.
const BOX_ROWS: usize = 4;
/// Rows of the opening scene: below the least it is not drawn.
const SCENE: (u16, u16) = (8, 22);

/// The column the box and the conversation share.
pub(crate) fn column(area: Rect) -> Rect {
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
/// them. Rows break between words, and inside one only when it is longer than a row. A space that
/// ends a full row hangs in the free column beside the frame. A line break begins a row, and a tab
/// reaches to the next fourth column.
fn typed(input: &str, cursor: usize, max: usize) -> (Vec<String>, (usize, usize)) {
    let mut rows = vec![String::new()];
    let (mut w, mut at, mut i) = (0, (0, 0), 0);
    let gap = [' ', '\t', '\n'];
    for word in input.split_inclusive(gap) {
        let ww = width(word.trim_end_matches(gap));
        if w > 0 && w + ww > max && ww <= max {
            rows.push(String::new());
            w = 0;
        }
        for ch in word.graphemes(true) {
            let cw = match ch {
                "\n" => 0,
                "\t" => (TAB - w % TAB).min(max.saturating_sub(w)).max(1),
                _ => width(ch),
            };
            if w + cw > max + usize::from(ch == " ") {
                rows.push(String::new());
                w = 0;
            }
            if i == cursor {
                at = (rows.len() - 1, w);
            }
            i += ch.chars().count();
            if ch == "\n" {
                rows.push(String::new());
                w = 0;
                continue;
            }
            if let Some(row) = rows.last_mut() {
                match ch {
                    "\t" => row.push_str(&" ".repeat(cw)),
                    _ => row.push_str(ch),
                }
            }
            w += cw;
        }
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
    rows_in(text, cursor, column(area).width)
}

/// The same for a box `width` columns wide.
fn rows_in(text: &str, cursor: usize, width: u16) -> u16 {
    let max = usize::from(width.saturating_sub(6)).max(1);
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
pub(crate) struct Said {
    pub knot: Span<'static>,
    line: Words,
    /// It holds the choice under the cursor.
    pub picked: bool,
    /// It holds one that takes the words of this card ([`Choice::takes_words`]).
    pub card: Option<(u8, i64)>,
    /// On the page of a piece of work: the card whose choices, at its foot, this is about.
    pub about: Option<(u8, i64)>,
    /// For each choice of a row of them, a word and the room after it, whether it is that one.
    apart: Vec<bool>,
    /// What is read next begins here (`ChatScroll::from`).
    begins: bool,
    /// The first and the last row that say how this work ended.
    pub over: Option<TaskId>,
    /// Somebody is on the work it names: light goes over the name, which is this wide in full.
    pub glints: Option<usize>,
    /// It is the first row of this.
    pub spot: Option<Spot>,
    /// The pictures it is a row of: of each, which row this is, and the column it begins at.
    pictures: Vec<(Rc<SlicedProtocol>, u16, u16)>,
}

/// What a stretch of rows of the conversation is, whatever stands above it: whoever scrolled up
/// keeps their place by it when other rows there become more or fewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot {
    /// A message, or how work ended, by its line in the talk, and the answer to it.
    Line(i64),
    Answer(i64),
    Work(TaskId),
    Card(OfferId),
    /// What was said beside the talk, by its place.
    Aside(usize),
    /// A card below the talk: what kind of card, and what it is about.
    Below(u8, i64),
}

/// The rows of `out` from the row `from` on are of `spot`.
fn begins(out: &mut [Said], from: usize, spot: Spot) {
    if let Some(row) = out.get_mut(from) {
        row.spot = Some(spot);
    }
}

/// The row now that was `row` when the rows were those of `was`. What is gone gives its place to
/// what followed it.
fn moved(was: &[(Spot, usize)], now: &[(Spot, usize)], rows: usize, row: usize) -> usize {
    let next = was.partition_point(|(_, start)| *start <= row);
    if next == 0 {
        // above the first of them stands what Theseus says before anything was said
        return row;
    }
    let find = |spot: &Spot| now.iter().position(|(s, _)| s == spot);
    let end = |i: usize| now.get(i + 1).map_or(rows, |(_, start)| *start);
    let (spot, start) = was[next - 1];
    if let Some(i) = find(&spot) {
        return (now[i].1 + row - start).min(end(i).saturating_sub(1));
    }
    let after = was[next..].iter().find_map(|(spot, _)| find(spot));
    after.map_or(row, |i| now[i].1)
}

enum Words {
    Line(Line<'static>),
    /// The row at this place of a long text, which is copied only once it is drawn.
    Of(Rc<Vec<String>>, usize, Style),
    /// The same of a text laid out as Markdown.
    Md(Rc<Vec<md::Row>>, usize),
    /// A line that leads somewhere.
    Link(Line<'static>, Link),
}

impl Said {
    pub fn new(knot: Span<'static>, line: impl Into<Line<'static>>) -> Said {
        Said::of(knot, Words::Line(line.into()))
    }

    /// It is a row of choices that is wider than `w`.
    fn breaks(&self, w: usize) -> bool {
        match &self.line {
            Words::Line(line) if self.apart.len() > 1 => line.width() > w + 2,
            _ => false,
        }
    }

    /// A row of choices on as many rows as it needs: one that cannot be seen cannot be picked.
    fn broken(self, w: usize) -> Vec<Said> {
        if !self.breaks(w) {
            return vec![self];
        }
        let Words::Line(line) = self.line else {
            return Vec::new();
        };
        let mut rows: Vec<(Vec<Span<'static>>, bool)> = Vec::new();
        for (pair, here) in line.spans.chunks(2).zip(self.apart) {
            let wide = |spans: &[Span]| spans.iter().map(Span::width).sum::<usize>();
            match rows.last_mut() {
                Some((row, picked)) if wide(row) + pair[0].width() <= w => {
                    row.extend_from_slice(pair);
                    *picked |= here;
                }
                _ => rows.push((pair.to_vec(), here)),
            }
        }
        let row = |(spans, picked)| Said {
            picked,
            card: self.card,
            over: self.over,
            ..Said::new(self.knot.clone(), spans)
        };
        let mut rows: Vec<Said> = rows.into_iter().map(row).collect();
        if let Some(spot) = self.spot {
            begins(&mut rows, 0, spot);
        }
        rows
    }

    fn of(knot: Span<'static>, line: Words) -> Said {
        crate::table::looked_at();
        Said {
            knot,
            line,
            picked: false,
            card: None,
            about: None,
            apart: Vec::new(),
            begins: false,
            over: None,
            glints: None,
            spot: None,
            pictures: Vec::new(),
        }
    }

    /// What it says, however it is drawn now.
    pub(super) fn says<H: Hasher>(&self, to: &mut H) {
        match &self.line {
            Words::Of(rows, i, _) => rows[*i].hash(to),
            _ => self
                .line()
                .spans
                .iter()
                .for_each(|s| to.write(s.content.as_bytes())),
        }
    }

    pub(super) fn is_bare(&self) -> bool {
        let nothing = match &self.line {
            Words::Of(rows, i, _) => rows[*i].is_empty(),
            _ => self.line().width() == 0,
        };
        !self.begins_card() && nothing
    }

    /// What it says hangs on a knot of its own, as the head of every card does.
    pub(super) fn begins_card(&self) -> bool {
        self.knot.content != "│"
    }

    /// It begins what the sovereign said.
    fn is_theirs(&self) -> bool {
        self.knot.content == "●"
    }

    pub(super) fn line(&self) -> Line<'static> {
        match &self.line {
            Words::Line(line) => line.clone(),
            Words::Of(rows, i, style) => Line::from(span(rows[*i].clone(), *style)),
            Words::Md(rows, i) => match &rows[*i] {
                md::Row::Text(line, _) => line.clone(),
                md::Row::Picture { .. } => Line::default(),
            },
            Words::Link(line, _) => line.clone(),
        }
    }

    pub(super) fn links(&self) -> &[Link] {
        match &self.line {
            Words::Md(rows, i) => match &rows[*i] {
                md::Row::Text(_, links) => links,
                md::Row::Picture { .. } => &[],
            },
            Words::Link(_, link) => std::slice::from_ref(link),
            _ => &[],
        }
    }
}

/// From this many bytes on, the rows of a plain text are kept from one frame to the next. Those of
/// Markdown always are: it takes longer.
const LONG: usize = 4096;

/// The rows of the texts of the last frame, so that a key does not lay them all out again. They
/// are found by a hash of their ends, so that a long text is not read through to look for it.
#[derive(Default)]
pub(crate) struct Wrapped(HashMap<u64, Vec<Kept>>, md::Growing);

struct Kept {
    text: String,
    w: usize,
    rows: Rows,
    /// Asked for since [`Wrapped::sweep`].
    used: bool,
}

enum Rows {
    Plain(Rc<Vec<String>>),
    /// With all the styles it was drawn in, so that another palette or colour depth is another.
    Md([Style; 3], md::Pieces),
}

impl Wrapped {
    /// What is kept of `text` in this width.
    fn kept(&mut self, text: &str, w: usize) -> (&mut Vec<Kept>, impl Fn(&Kept) -> bool) {
        const END: usize = 64;
        let bytes = text.as_bytes();
        let mut hash = DefaultHasher::new();
        let ends = (
            &bytes[..bytes.len().min(END)],
            &bytes[bytes.len().saturating_sub(END)..],
        );
        (bytes.len(), ends, w).hash(&mut hash);
        let same = move |k: &Kept| k.w == w && k.text == text;
        (self.0.entry(hash.finish()).or_default(), same)
    }

    fn rows(&mut self, text: &str, w: usize) -> Rc<Vec<String>> {
        if text.len() < LONG {
            return Rc::new(wrap(text, w));
        }
        let (kept, same) = self.kept(text, w);
        for k in kept.iter_mut() {
            if let Rows::Plain(rows) = &k.rows
                && same(k)
            {
                k.used = true;
                return rows.clone();
            }
        }
        let rows = Rc::new(wrap(text, w));
        kept.push(Kept {
            text: text.to_owned(),
            w,
            rows: Rows::Plain(rows.clone()),
            used: true,
        });
        rows
    }

    /// `text` laid out as Markdown, plain words in `base`.
    fn md(&mut self, text: &str, base: Style, w: usize, s: Sty) -> md::Pieces {
        let look = md::looks(base, s);
        // an answer that was given just now is laid out but for its end
        let given = self.1.goes_on(text, base, w, s);
        let given = given.then(|| self.1.lay(text, base, w, s));
        let (kept, same) = self.kept(text, w);
        for k in kept.iter_mut() {
            if let Rows::Md(drawn, rows) = &k.rows
                && *drawn == look
                && same(k)
            {
                k.used = true;
                return rows.clone();
            }
        }
        let rows = given.unwrap_or_else(|| Rc::new(vec![Rc::new(md::rows(text, base, w, s))]));
        kept.push(Kept {
            text: text.to_owned(),
            w,
            rows: Rows::Md(look, rows.clone()),
            used: true,
        });
        rows
    }

    /// The same for a text that is being written.
    fn grows(&mut self, text: &str, base: Style, w: usize, s: Sty) -> md::Pieces {
        self.1.lay(text, base, w, s)
    }

    /// Lets go of what the last frame did not show.
    pub(super) fn sweep(&mut self) {
        self.0.retain(|_, kept| {
            kept.retain_mut(|k| std::mem::take(&mut k.used));
            !kept.is_empty()
        });
    }
}

/// The columns the names of `list` take, with the room around them.
fn name_columns(list: &[(&str, &str)]) -> usize {
    list.iter().map(|(n, _)| width(n)).max().unwrap_or(0) + 4
}

/// Lets the terminal open what the `cols` cells from `(x, y)` lead to. Each cell carries the
/// whole address, because only the cells that change are sent.
pub(super) fn lead_to(buf: &mut Buffer, (x, y): (u16, u16), cols: u16, to: &str) {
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

/// A bare stretch of thread.
pub(super) fn bare(s: Sty) -> Said {
    Said::new(span("│", s.dim), Line::default())
}

/// The upper edge of a picture's frame. It names one that was sent as its tag does, or by the
/// number alone, for which a frame is made wider if it has to be.
fn edge(shown: &Shown, number: Option<u32>) -> String {
    let cols = usize::from(shown.cells().0);
    let name = number.map_or_else(String::new, |n| {
        let name = format!(" Image {n} ");
        match width(&name) <= cols {
            true => name,
            false => format!(" {n} "),
        }
    });
    let fill = "─".repeat(cols.saturating_sub(width(&name)));
    format!("┌{name}{fill}┐")
}

/// Pictures side by side, each in a frame below its upper edge, as rows that `hang` begins, `from`
/// columns in.
fn framed(
    out: &mut Vec<Said>,
    line: &[(Shown, String)],
    from: u16,
    s: Sty,
    hang: &mut dyn FnMut(Line<'static>) -> Said,
) {
    let Some(tall) = line.iter().map(|(shown, _)| shown.cells().1).max() else {
        return;
    };
    for y in 0..tall + 2 {
        let (mut spans, mut pictures, mut x) = (Vec::new(), Vec::new(), from);
        for (shown, top) in line {
            let (rows, inner) = (shown.cells().1, width(top) - 2);
            if x > from {
                spans.push(span(" ", s.dim));
            }
            if y == 0 {
                spans.push(span(top.clone(), s.dim));
            } else if y <= rows {
                let row = match shown {
                    Shown::Waiting(_) if y == 1 => {
                        span(fit(s.lang.pic.being_drawn, inner), s.dim).into()
                    }
                    Shown::Ink(ink) => ink[usize::from(y - 1)].clone(),
                    Shown::Pixels(p) => {
                        pictures.push((p.clone(), y - 1, x + 1));
                        Line::default()
                    }
                    _ => Line::default(),
                };
                let rest = " ".repeat(inner - row.width());
                spans.push(span("│", s.dim));
                spans.extend(row.spans);
                spans.push(span(format!("{rest}│"), s.dim));
            } else if y == rows + 1 {
                spans.push(span(format!("└{}┘", "─".repeat(inner)), s.dim));
            } else {
                spans.push(span(" ".repeat(inner + 2), s.dim));
            }
            x += inner as u16 + 3;
        }
        out.push(Said {
            pictures,
            ..hang(spans.into())
        });
    }
}

/// What tmux hands on to its terminal lands where the cursor is there, which follows only what
/// tmux draws itself and when: it may still be in the box. Wiping a cell takes it along at once.
fn in_place(buf: &mut Buffer, at: (u16, u16)) {
    if let Some(cell) = buf.cell_mut(at)
        && cell.symbol().starts_with("\x1bPtmux;")
    {
        // in the terminal's own colour, and with the colours of the cell kept
        let symbol = format!("\x1b7\x1b[49m\x1b[X\x1b8{}", cell.symbol());
        cell.set_symbol(&symbol);
    }
}

impl Tui {
    /// `text` wrapped, its first row hung on `knot`.
    pub(super) fn block(
        &self,
        out: &mut Vec<Said>,
        knot: Span<'static>,
        text: &str,
        style: Style,
        w: usize,
        s: Sty,
    ) {
        let rows = self.wrapped.borrow_mut().rows(text, w);
        let from = out.len();
        let row = |i| Said::of(span("│", s.dim), Words::Of(rows.clone(), i, style));
        out.extend((0..rows.len()).map(row));
        out[from].knot = knot;
    }

    /// What Theseus or its crew wrote, as Markdown, its first row hung on `knot`.
    pub(super) fn written(
        &self,
        out: &mut Vec<Said>,
        knot: Span<'static>,
        text: &str,
        base: Style,
        w: usize,
        s: Sty,
    ) {
        let pieces = self.wrapped.borrow_mut().md(text, base, w, s);
        self.laid_out(out, knot, &pieces, w, s);
    }

    /// [`Tui::written`], for what is being written.
    pub(super) fn being_written(
        &self,
        out: &mut Vec<Said>,
        knot: Span<'static>,
        text: &str,
        base: Style,
        w: usize,
        s: Sty,
    ) {
        let pieces = self.wrapped.borrow_mut().grows(text, base, w, s);
        self.laid_out(out, knot, &pieces, w, s);
    }

    fn laid_out(
        &self,
        out: &mut Vec<Said>,
        knot: Span<'static>,
        pieces: &md::Pieces,
        w: usize,
        s: Sty,
    ) {
        let from = out.len();
        for rows in pieces.iter() {
            for (i, row) in rows.iter().enumerate() {
                match row {
                    md::Row::Text(..) => {
                        out.push(Said::of(span("│", s.dim), Words::Md(rows.clone(), i)));
                    }
                    md::Row::Picture { lead, src, alt } => self.picture(out, lead, src, alt, w, s),
                }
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
            true => Shown::Not(Phrase::of(|l| l.pic.on_the_web)),
            false => {
                let file = md::file(src);
                let room = room.saturating_sub(2) as u16;
                self.pictures.show(&file, room, self.look())
            }
        };
        match shown {
            Shown::Not(why) => {
                let text = format!("{} · {}", md::named(alt, src, self.lang), why.is(self.lang));
                let mut said = hang(span(fit(&text, room), s.dim).into());
                if let Some(to) = md::address(src) {
                    let cols = width(&text).min(room) as u16;
                    said.line = Words::Link(said.line(), (used as u16, cols, to));
                }
                out.push(said);
                return;
            }
            shown => {
                let top = edge(&shown, None);
                framed(out, &[(shown, top)], used as u16, s, &mut hang);
            }
        }
        let alt = theseus_ledger::plain(alt.trim());
        if !alt.is_empty() {
            out.push(hang(span(fit(&alt, room), s.dim).into()));
        }
    }

    /// What is in the box, or will be in a moment.
    fn box_line(&self) -> &Typed {
        self.ahead.as_ref().unwrap_or(&self.console.line)
    }

    /// How many rows the box takes, its frame included.
    pub(super) fn box_height(&self, area: Rect) -> u16 {
        let line = self.box_line();
        box_rows(&line.text, line.cursor, area) + 2
    }

    /// The opening screen: the ship, a thread from it to the box, a greeting, and what a first
    /// message can be. On a small terminal the ship gives way first. Returns the cursor.
    pub(super) fn home(&mut self, buf: &mut Buffer, area: Rect, s: Sty) -> Position {
        let col = column(area);
        let bh = self.box_height(area);
        let mut area = area;
        if let Some(wrong) = self.trouble(s) {
            put(buf, Rect { height: 1, ..col }, 0, &wrong);
            area.y += 1;
            area.height -= 1;
        }
        let room = area.height - 1;
        let text = Rect {
            x: col.x + 3,
            width: col.width.saturating_sub(4),
            ..area
        };
        let greeting = self.greeting(usize::from(text.width), area.height >= TALL, s);
        let said = greeting.len() as u16;
        let list = self.home_list(usize::from(col.width.saturating_sub(2)), s);
        let shown = list.len() as u16;
        // the turn of the thread, the greeting, a box of one row, the examples
        let rest = 2 + said + 1 + 3 + 1 + shown;
        let art = room.saturating_sub(rest).min(SCENE.1);
        let drawn = art >= SCENE.0 && area.width >= 60;
        // the rows left free beside the words, spent first above the box, then under it
        let free = room.saturating_sub(said + 3 + shown);
        let (above, under) = (free.min(1), free.saturating_sub(1).min(1));
        let greet = if drawn {
            area.y + (room - rest - art) / 2 + art + 2
        } else {
            area.y + (free - above - under) / 2
        };
        self.chat.home_sky = 0;
        // a long message takes the rows of the greeting, last ones first
        let top = (greet + said + above).min(area.y + room.saturating_sub(bh));
        // the question before yolo lies on top of them, and needs its room
        let top = top.max(area.y + self.before_yolo_height(area, bh));
        if drawn {
            let sky = Rect {
                height: greet - 2 - area.y,
                ..area
            };
            self.chat.home_sky = sky.y + sky.height - buf.area.y;
            let from = self.scene(buf, sky, art);
            self.thread(buf, from, greet - 2, (col.x, top), s);
        }
        for (y, line) in (greet..top).zip(&greeting) {
            put(buf, Rect { y, ..text }, 0, line);
        }
        self.chat.home_box = top - buf.area.y;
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
            let rows = top + bh + under..area.y + room;
            for (y, line) in rows.zip(list) {
                let row = Rect {
                    x: col.x + 2,
                    y,
                    width: col.width.saturating_sub(2),
                    height: 1,
                };
                put(buf, row, 0, &line);
            }
        }
        cursor
    }

    /// What Theseus says first, and what waits or what can be said, wrapped to `w` columns.
    fn greeting(&self, w: usize, tall: bool, s: Sty) -> Vec<Line<'static>> {
        let hello = match &self.project {
            Some(name) => self.lang.greet.hello_in(&name),
            None => self.lang.greet.hello.to_owned(),
        };
        let lines = |text: &str, style: Style| {
            let rows = wrap(text, w).into_iter();
            rows.map(move |l| Line::from(span(l, style)))
                .collect::<Vec<_>>()
        };
        let mut out = lines(&hello, s.bold);
        let open = self.snap.needs_you();
        if open > 0 {
            let flag = format!("⚑ {}", self.lang.view.wants_you(open));
            let (key, name) = (View::Deck.key(), View::Deck.name());
            let how = self.lang.greet.opens(&key, &name);
            if width(&flag) + 3 + width(&how) <= w {
                let how = span(format!(" · {how}"), s.dim);
                out.push(Line::from(vec![span(flag, s.red), how]));
            } else {
                out.extend(lines(&flag, s.red));
                out.extend(lines(&how, s.dim));
            }
        } else if let Some(why) = &self.adrift {
            out.extend(lines(why.is(self.lang), s.red));
        } else if self.world_page_broken() {
            // the top line says what is wrong with it
            let page = self.world_root.join("world.md");
            let text = self.lang.greet.mend_page(&page.display());
            out.extend(lines(&text, s.base));
        } else if self.unread().is_some() {
            // said below, whatever else there is to say
        } else if self.no_model() {
            let text = self.lang.greet.no_model;
            out.extend(lines(text, s.base));
            if tall && self.is_blank() {
                let text = self.lang.greet.or_goal;
                out.extend(lines(text, s.dim));
            }
        } else if let Some(why) = self.blocked() {
            out.extend(lines(&format!("✗ {why}"), s.red));
        } else if self.is_blank() {
            let text = self.lang.greet.blank;
            out.extend(lines(text, s.dim));
        } else {
            let text = if self.yolo() {
                self.lang.greet.yolo
            } else {
                self.lang.greet.usual
            };
            out.extend(lines(text, s.dim));
        }
        if let Some(why) = self.unread() {
            out.extend(lines(&self.lang.conn.unreadable(&why), s.red));
            out.extend(lines(self.lang.conn.mend, s.dim));
        }
        // nothing else says it here
        out.extend(
            self.told_in_short(w, false, s)
                .filter(|_| self.underway.is_open()),
        );
        if let Some(t) = &self.ground.now {
            out.extend(lines(&format!("✗ {}.", t.what(self.lang)), s.red));
            out.extend(lines(t.safe(self.lang), s.base));
            out.extend(lines(t.mend(self.lang), s.base));
        }
        out
    }

    /// What has given way under the project, last in the talk while it is so.
    fn ground_card(&self, out: &mut Vec<Said>, w: usize, s: Sty) {
        if let Some(t) = &self.ground.now {
            self.block(
                out,
                span("✗", s.red),
                &format!("{}.", t.what(self.lang)),
                s.red,
                w,
                s,
            );
            self.block(out, span("│", s.dim), t.safe(self.lang), s.base, w, s);
            self.block(out, span("│", s.dim), t.mend(self.lang), s.base, w, s);
            out.push(bare(s));
        }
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
        let run = self.opening.map_or(1.0, |(at, takes)| eased(at, takes));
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
        // what is under way has the row between the talk and the box
        let line = u16::from(self.place == Place::Line);
        let gone = self.cast_off.map_or(1.0, |at| eased(at, CAST_OFF));
        if gone < 1.0 {
            let from = f64::from(self.chat.home_box);
            top = (from + (f64::from(low) - from) * gone).round() as u16;
            top = top.clamp(body.y, low);
            self.sail_off(buf, body, gone);
        } else {
            self.cast_off = None;
        }
        let w = usize::from(col.width.saturating_sub(4));
        // on the way of a jump the rows are those of the last frame, unless something is new
        let (mut rows, open) = match self.chat.kept.take() {
            Some(rows) => (rows, Vec::new()),
            None => {
                let mut rows = self.said(w, s);
                if rows.iter().any(|r| r.breaks(w)) {
                    rows = rows.into_iter().flat_map(|r| r.broken(w)).collect();
                }
                // what was said last and the card under it, if there is room for both
                let newest = rows.iter().rposition(|r| r.is_theirs()).unwrap_or(0);
                let was = self.unfold_card();
                let mut open = self.first_goal_rows(w, s);
                let room = usize::from(top - body.y);
                if self.fold_card(was, rows.len() - newest + open.len() <= room) {
                    open = self.first_goal_rows(w, s);
                }
                begins(&mut open, 0, Spot::Below(11, 0));
                self.chat.goal_at = (!open.is_empty()).then(|| (rows.len(), self.goal_card()));
                (rows, open)
            }
        };
        let sky = if gone < 1.0 {
            0
        } else {
            self.globe(buf, body, rows.len() + open.len(), s)
        };
        rows.extend(open);
        let body = Rect {
            y: body.y + sky,
            height: body.height - sky,
            ..body
        };
        let height = usize::from(top - body.y);
        let last = rows.len().saturating_sub(height);
        // whoever reads further up keeps their place, whatever became more or fewer rows above it
        let spots = rows.iter().enumerate();
        let spots: Vec<_> = spots.filter_map(|(i, r)| Some((r.spot?, i))).collect();
        if let Some(row) = self.chat.top {
            let to = moved(&self.chat.spots, &spots, rows.len(), row);
            if to != row {
                // it stands where it stood, so nothing goes by on the way there
                self.chat.glides = None;
                self.chat.seen = to.min(last);
                self.chat.top = Some(to);
            }
        }
        self.chat.spots = spots;
        // a long reply is read from its beginning
        let full = usize::from(low - body.y);
        if let Some(row) = rows.iter().position(|r| r.begins)
            && self.chat.from.take().is_some()
            && rows.len() - row > full
        {
            self.chat.top = Some(row);
        }
        let mut at = self.chat.top.unwrap_or(last).min(last);
        let picked = rows.iter().position(|r| r.picked);
        let below = |at: usize, row: usize| row + usize::from(at < last) >= at + height;
        let cards = read::cards(&rows, self.chat.goal_at);
        let takes = self.pick_takes_words();
        let goes_on = std::mem::take(&mut self.chat.goes_on);
        if (std::mem::take(&mut self.chat.reveal) || goes_on)
            && let Some(picked) = picked
        {
            let card = read::card_at(&cards, picked).filter(|_| takes);
            let out = |c: &&read::Card| c.rows.start < at || below(at, c.rows.end - 1);
            let card = card.filter(out);
            let new = card.and_then(|c| Some((c, self.chat.read.unread(&rows, c)?)));
            let to = match new {
                // the words it takes, all at once or from where they went on
                Some((card, row)) if goes_on || card.rows.len() < height => {
                    Some(read::goes_on(card, row, height))
                }
                // the choice, with the row or two that say what it is about
                _ if picked < at + 2 || below(at, picked) => {
                    Some(picked.saturating_sub(height / 2))
                }
                _ => None,
            };
            if let Some(to) = to {
                at = to.min(last);
                self.chat.top = (at < last).then_some(at);
            }
        }
        let same = self.chat.rows == rows.len() && self.chat.height == height;
        self.chat.at = at;
        self.chat.rows = rows.len();
        self.chat.height = height;
        // a picture costs more to move than there is to see of it
        let near = self.chat.seen.min(at)..(self.chat.seen.max(at) + height).min(rows.len());
        let glides = self.motion && same && !rows[near].iter().any(|r| !r.pictures.is_empty());
        let seen = self.chat.glide(at, glides);
        let shown = rows.len().min(height);
        // What is written over a picture would stay on it, so it ends above the list of commands
        // and above the count of rows below.
        let list = self.command_rows(usize::from(col.width)).len();
        let free = shown.saturating_sub(list.max(usize::from(at < last)));
        // what goes by on the way is not read
        let in_sight = match self.chat.glides {
            Some(_) => seen..seen,
            None => seen..seen + free,
        };
        let card = picked.and_then(|row| read::card_at(&cards, row));
        let card = card.filter(|_| takes);
        let over: Vec<TaskId> = (rows[in_sight.clone()].iter())
            .filter_map(|r| r.over)
            .collect();
        self.chat.read.drawn(&rows, &cards, in_sight, card);
        self.chat.hidden = picked.is_some_and(|row| row < at || below(at, row))
            || card.is_some_and(|c| self.chat.read.unread(&rows, c).is_some());
        over.into_iter().for_each(|task| self.saw_end(task));
        let first = top - shown as u16;
        if sky > 0 {
            for y in body.y..first {
                buf.set_span(col.x, y, &span("│", s.dim), 1);
            }
        }
        for (i, said) in rows.iter().skip(seen).take(shown).enumerate() {
            let y = first + i as u16;
            buf.set_string(col.x, y, " ".repeat(usize::from(col.width)), s.base);
            buf.set_span(col.x, y, &said.knot, 1);
            let line = Rect {
                x: col.x + 3,
                y,
                width: col.width.saturating_sub(4),
                height: 1,
            };
            let mut words = said.line();
            if let Some(whole) = said.glints {
                // only here, so that a name out of sight costs no frames
                let name = words.spans[1].clone();
                words.spans.splice(1..2, self.glint(&name, 0, whole));
            }
            put(buf, line, 0, &words);
            for (from, cols, to) in said.links() {
                lead_to(buf, (line.x + from, y), *cols, to);
            }
        }
        self.draw_pictures(buf, &rows[seen..seen + free], (col.x + 3, first));
        // pictures are asked for in every frame, or let go
        let plain = || rows.iter().all(|r| r.pictures.is_empty());
        self.chat.kept = (self.chat.glides.is_some() && plain()).then_some(rows);
        if at < last {
            // it has a row of its own, so that no line is cut in half
            let (x, w) = (col.x + 1, usize::from(col.width) - 1);
            buf.set_string(x, top - 1, " ".repeat(w), s.base);
            let more = Line::from(vec![
                span(
                    format!(" {} · ", self.lang.view.below(&(last - at + 1))),
                    s.dim,
                ),
                span("End", s.bold),
                span(format!("{} ", self.lang.view.latest), s.dim),
            ]);
            let w = more.width() as u16;
            buf.set_line(col.x + col.width.saturating_sub(w), top - 1, &more, w);
        }
        self.talk_box(
            buf,
            Rect {
                y: top + line,
                height: bh,
                ..col
            },
            shown > 0 && line == 0,
            s,
        )
    }

    /// The pictures of a message, under its words, as many side by side as there is room for. Its
    /// tags name them already, so one that cannot be drawn only says why.
    fn sent(&self, out: &mut Vec<Said>, pictures: &[Attachment], w: usize, s: Sty) {
        let mut hang = |line: Line<'static>| Said::new(span("│", s.dim), line.spans);
        let (ledger, room) = (self.reader.path(), w.saturating_sub(2) as u16);
        let mut line: Vec<(Shown, String)> = Vec::new();
        for picture in pictures {
            match self.pictures.show_sent(ledger, picture, room, self.look()) {
                Shown::Not(why) => {
                    framed(out, &std::mem::take(&mut line), 0, s, &mut hang);
                    let text = format!("{} · {}", picture.tag(), why.is(self.lang));
                    out.push(hang(span(fit(&text, w), s.dim).into()));
                }
                shown => {
                    let top = edge(&shown, Some(picture.number));
                    let used: usize = line.iter().map(|(_, top)| width(top) + 1).sum();
                    if used + width(&top) > w {
                        framed(out, &std::mem::take(&mut line), 0, s, &mut hang);
                    }
                    line.push((shown, top));
                }
            }
        }
        framed(out, &line, 0, s, &mut hang);
    }

    /// Draws the pictures among `rows`, the first of which is at `(x, y)`: of each, the part
    /// that is in sight.
    pub(super) fn draw_pictures<R: Borrow<Said>>(
        &self,
        buf: &mut Buffer,
        rows: &[R],
        (x, y): (u16, u16),
    ) {
        let rows_of = rows.iter().enumerate();
        let parts = rows_of.flat_map(|(i, row)| row.borrow().pictures.iter().map(move |p| (i, p)));
        for (i, (picture, skip, from)) in parts {
            if i > 0 && *skip > 0 {
                continue; // it was drawn from the first of its rows here
            }
            self.pictures.in_sight(picture);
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
            if !matches!(picture.as_ref(), SlicedProtocol::Kitty(_)) {
                (area.y..area.y + n).for_each(|y| in_place(buf, (area.x, y)));
            }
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
        // the window may be smaller by now than the one it began in
        let low = (sky.y + sky.height).min(body.y + body.height + up);
        for y in (sky.y + up).max(body.y + up)..low {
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
        let told_goal = self.first_goal.as_ref().map_or(&[][..], |f| &f.told);
        let mut pieces = told_goal.iter().peekable();
        let asides = &self.console.asides;
        let mut told = 0;
        let mut aside = |out: &mut Vec<Said>, before: i64| {
            loop {
                // the first goal, where it was talked over
                while let Some((piece, ..)) = pieces.next_if(|(_, since, after)| {
                    *after < before && (*since <= told || asides.len() <= told)
                }) {
                    out.extend(self.first_goal_told(*piece, w, s));
                }
                let Some(a) = asides.get(told).filter(|a| a.after < before) else {
                    break;
                };
                let (knot, style) = match a.who {
                    Speaker::You => (span("●", s.base), s.bold),
                    Speaker::Theseus => (span("│", s.dim), s.base),
                    Speaker::Refused => (span("✗", s.red), s.red),
                };
                let first = out.len();
                self.block(out, knot, a.text.is(self.lang), style, w, s);
                out[first].begins = self.chat.from == Some(told);
                begins(out, first, Spot::Aside(told));
                out.push(bare(s));
                told += 1;
            }
        };
        let live = self.choices();
        let again = self.snap.talk.unanswered();
        // the answer being given belongs to the first message without one
        let mut speaking = self.speaking.as_ref();
        let mut waits = false;
        let mut from = self.snap.talk.lines.first().map_or(i64::MAX, |l| l.id);
        let newest = self.snap.talk.newest().map(|(id, ..)| id);
        let back = self.snap.talk.brought_back();
        if self.is_blank() && self.project.is_some() && self.talks() {
            let kept = self.lang.talk.kept_here;
            self.block(&mut out, span("│", s.dim), kept, s.dim, w, s);
            out.push(bare(s));
        }
        for line in &self.snap.talk.lines {
            self.answers_told(&mut out, from, line.id, w, s);
            from = line.id;
            aside(&mut out, line.id);
            let first = out.len();
            match &line.what {
                What::Said {
                    text,
                    about,
                    passed,
                    reply,
                    offers,
                    acts,
                    earlier,
                    pictures,
                    ..
                } => {
                    self.block(&mut out, span("●", s.base), text, s.bold, w, s);
                    self.sent(&mut out, pictures, w, s);
                    if let Some((of, words)) = about {
                        let what = match of {
                            Ref::Proposal(_) => self.lang.talk.a_change,
                            Ref::Task(_) => self.lang.talk.a_work,
                            _ => self.lang.talk.a_question,
                        };
                        let words = md::flat(words.is(self.lang));
                        let text = match passed {
                            true => self.lang.talk.to_crew(&words),
                            false => self.lang.talk.about(&what, &words),
                        };
                        out.push(Said::new(span("│", s.dim), span(fit(&text, w), s.dim)));
                    }
                    for line in earlier {
                        self.block(&mut out, span("│", s.dim), line.is(self.lang), s.dim, w, s);
                    }
                    out.push(bare(s));
                    // what was started is named over the answer that is about it
                    for o in offers.iter().filter(|o| self.folds(o)) {
                        let from = out.len();
                        out.push(self.started(o, w, s));
                        begins(&mut out, from, Spot::Work(o.task));
                    }
                    let answer = out.len();
                    match reply {
                        Reply::Given {
                            text,
                            failed,
                            stopped,
                        } => {
                            if !text.is_empty() {
                                self.written(&mut out, span("│", s.dim), text, s.base, w, s);
                                out.push(bare(s));
                            }
                            if text.is_empty()
                                && failed.is_none()
                                && !stopped
                                && offers.is_empty()
                                && acts.is_empty()
                            {
                                let line = self.lang.talk.nothing_to_say;
                                out.push(Said::new(span("│", s.dim), span(line, s.dim)));
                                out.push(bare(s));
                            }
                            if let Some(why) = failed {
                                let what = if text.is_empty() {
                                    self.lang.talk.no_answer
                                } else {
                                    self.lang.talk.broke_off
                                };
                                let why = format!("{what}: {}", why.is(self.lang));
                                self.block(&mut out, span("✗", s.red), &why, s.red, w, s);
                                out.push(bare(s));
                            }
                            if *stopped {
                                let note = if text.is_empty() {
                                    self.lang.talk.stopped_before
                                } else {
                                    self.lang.talk.stopped_here
                                };
                                out.push(Said::new(span("│", s.dim), span(note, s.dim)));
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
                                self.being_written(&mut out, span("│", s.dim), text, s.base, w, s);
                            }
                            let doing = if self.hushed {
                                self.lang.work.stops
                            } else if now.is_some_and(|n| n.looking) {
                                self.lang.talk.looking
                            } else if text.is_empty() {
                                self.lang.talk.thinking
                            } else {
                                self.lang.talk.answering
                            };
                            let line = format!("{} {doing}", self.oars());
                            out.push(Said::new(span("│", s.dim), span(line, s.dim)));
                            out.push(bare(s));
                        }
                        Reply::Open(text) => {
                            self.written(&mut out, span("│", s.dim), text, s.base, w, s);
                            let line = if self.elsewhere {
                                self.lang.card.elsewhere
                            } else {
                                self.lang.talk.to_go_on
                            };
                            out.push(Said::new(span("│", s.dim), span(line, s.dim)));
                            out.push(bare(s));
                        }
                        Reply::Waiting => {
                            let line = self.lang.talk.waits_turn;
                            let next = !std::mem::replace(&mut waits, true);
                            let line = if self.elsewhere && next {
                                self.lang.card.elsewhere
                            } else {
                                line
                            };
                            out.push(Said::new(span("│", s.dim), span(line, s.dim)));
                            out.push(bare(s));
                        }
                    }
                    if out.len() == answer && offers.iter().any(|o| self.folds(o)) {
                        out.push(bare(s));
                    }
                    begins(&mut out, answer, Spot::Answer(line.id));
                    for o in offers.iter().filter(|o| !self.folds(o)) {
                        let from = out.len();
                        if back == Some(o) {
                            let line = self.lang.talk.card_below(&o.title);
                            out.push(Said::new(span("◇", s.dim), span(fit(&line, w), s.dim)));
                        } else {
                            self.offer(&mut out, o, w, s);
                        }
                        begins(&mut out, from, Spot::Work(o.task));
                        out.push(bare(s));
                    }
                    for a in acts {
                        let from = out.len();
                        self.act(&mut out, a, newest == Some(line.id), w, s);
                        begins(&mut out, from, Spot::Card(a.id));
                        out.push(bare(s));
                    }
                    if again.is_some_and(|(id, ..)| id.0 == line.id) {
                        let again = [
                            (Choice::Resend, self.lang.act.resend),
                            (Choice::Rewrite, self.lang.pic.change),
                        ];
                        out.push(self.choice_row(&again, s));
                        out.push(bare(s));
                    }
                }
                What::Ordered(o) => {
                    let from = out.len();
                    self.offer(&mut out, o, w, s);
                    // the sovereign's own words, but for the first goal, told just above
                    let first = self.first_goal.as_ref().and_then(|f| f.g.task);
                    if first != Some(o.task.0) && !self.folds(o) {
                        out[from].knot = span("●", s.base);
                    }
                    out.push(bare(s));
                }
                What::Ended {
                    task,
                    title,
                    status,
                    stopped,
                    report,
                    again,
                    cut_short,
                } => {
                    let how = match stopped {
                        true => self.lang.stand.stopped,
                        false => status.said(self.lang),
                    };
                    // as the sovereign wanted: nothing to act on
                    let calm = *status == TaskStatus::Done || *stopped || *again;
                    let picked = self.picks_work(*task) && self.ends_last(*task, line.id);
                    let from = out.len();
                    out.push(self.tag(title, how, (!calm, picked), w, s));
                    out[from].over = Some(*task);
                    if let Some(report) = report {
                        self.written(
                            &mut out,
                            span("│", s.dim),
                            report.is(self.lang),
                            s.base,
                            w,
                            s,
                        );
                    }
                    if *stopped {
                        let line = self.lang.card.you_stopped;
                        out.push(Said::new(span("│", s.dim), span(line, s.dim)));
                    }
                    if let Some(changed) = self.changed.of(*task) {
                        out.push(bare(s));
                        super::session::changed_brief(&mut out, changed, w, s);
                    }
                    if live.contains(&Choice::Again(*task)) && self.promises(*task) {
                        self.block(
                            &mut out,
                            span("│", s.dim),
                            self.lang.card.plans,
                            s.base,
                            w,
                            s,
                        );
                    }
                    let again = again_word(*stopped, *cut_short, self.lang);
                    let choices = [
                        (Choice::Again(*task), again),
                        (Choice::TalkOver(*task), self.lang.act.talk_over),
                        (Choice::Changes(*task), self.lang.act.show_changes),
                        (Choice::WhyWork(*task), self.lang.act.why),
                    ];
                    out.push(Said {
                        over: Some(*task),
                        ..self.choices_among(&live, &choices, s)
                    });
                    out.push(bare(s));
                }
                What::Again(offer) => {
                    self.offer(&mut out, offer, w, s);
                    out.push(bare(s));
                }
            }
            begins(&mut out, first, Spot::Line(line.id));
        }
        self.answers_told(&mut out, from, i64::MAX, w, s);
        aside(&mut out, i64::MAX);
        self.below(&mut out, back, w, s);
        self.wrapped.borrow_mut().sweep();
        out
    }

    /// The cards that stand below the talk, whatever they are about.
    fn below(&self, out: &mut Vec<Said>, back: Option<&Offer>, w: usize, s: Sty) {
        let mut card = |kind: u8, id: i64, draw: &dyn Fn(&mut Vec<Said>)| {
            let from = out.len();
            draw(out);
            begins(out, from, Spot::Below(kind, id));
        };
        if self.help_is_folded() {
            card(0, 0, &|out| {
                out.push(self.choice_row(&[(Choice::AllHelp, self.lang.act.all_help)], s));
                out.push(bare(s));
            });
        }
        card(1, 0, &|out| self.font_rows(out, w, s));
        if let Some(o) = back {
            card(2, o.task.0, &|out| {
                self.offer(out, o, w, s);
                out.push(bare(s));
            });
        }
        if let Some(p) = self.change_shown() {
            card(3, p.id.0, &|out| self.change_card(out, p, w, s));
        }
        card(4, 0, &|out| self.rule_cards(out, w, s));
        for t in self.left_elsewhere() {
            if let Some(task) = self.snap.task(t) {
                card(5, t.0, &|out| {
                    self.block(out, span("◆", s.dim), task.called(self.lang), s.bold, w, s);
                    self.left(out, t, w, s);
                    out.push(bare(s));
                });
            }
        }
        for (work, parts) in self.parts_cards() {
            card(6, work.0, &|out| self.parts_card(out, work, &parts, w, s));
        }
        for p in self.snap.open_petitions() {
            card(7, p.id.0, &|out| self.question(out, p, w, s));
        }
        card(8, 0, &|out| self.held_card(out, w, s));
        card(9, 0, &|out| self.unseen_card(out, w, s));
        card(10, 0, &|out| self.ground_card(out, w, s));
    }

    /// A Task Theseus offered: what it is, what it serves, and where it stands. Once it was
    /// started it is a name over what is said about it.
    fn offer(&self, out: &mut Vec<Said>, o: &Offer, w: usize, s: Sty) {
        if self.folds(o) {
            return out.push(self.started(o, w, s));
        }
        self.offered(out, o, w, s);
    }

    fn offered(&self, out: &mut Vec<Said>, o: &Offer, w: usize, s: Sty) {
        if o.status == TaskStatus::Replaced {
            self.block(out, span("◇", s.dim), &o.title, s.dim, w, s);
            let line = match &o.replaced {
                Some((_, true)) | None => self.lang.card.replaced_below.to_owned(),
                Some((title, false)) => self.lang.card.replaced_later(&title),
            };
            return self.block(out, span("│", s.dim), &line, s.dim, w, s);
        }
        let knot = match o.status {
            TaskStatus::Proposed if o.follows.is_none() => span("◇", s.red),
            TaskStatus::Proposed => span("◇", s.dim),
            TaskStatus::Active => span("◆", s.base),
            _ => span("◆", s.dim),
        };
        self.block(out, knot, &o.title, s.bold, w, s);
        if o.status == TaskStatus::Active {
            return self.not_going(out, o, w, s);
        }
        let goal = self.called_at(&o.serves, o.told_at.as_deref());
        let mut about = self.lang.card.serves(&goal);
        if o.put_off {
            about.push_str(self.lang.card.put_off);
        }
        if o.by_order {
            about.push_str(self.lang.card.by_yolo);
        }
        out.push(Said::new(span("│", s.dim), span(fit(&about, w), s.dim)));
        self.agreed(out, &o.brief, w, s);
        for line in &o.pictures {
            self.block(out, span("│", s.dim), line.is(self.lang), s.dim, w, s);
        }
        match o.status {
            TaskStatus::Proposed if o.follows.is_some() => {
                let first = o.follows.as_deref().unwrap_or_default();
                let after = self.after(o.task);
                let after = after.unwrap_or_else(|| self.lang.stand.after(&first));
                let line = self.lang.card.comes(&after);
                out.push(Said::new(span("│", s.dim), span(fit(&line, w), s.dim)));
            }
            TaskStatus::Proposed => {
                if self.promises(o.task) {
                    self.block(out, span("│", s.dim), self.lang.card.plans, s.base, w, s);
                }
                let mut choices = vec![(Choice::Start(o.task), self.lang.act.start_it)];
                if !o.put_off {
                    choices.push((Choice::Later(o.task), self.lang.act.not_yet));
                }
                out.push(self.choice_row(&choices, s));
            }
            // it is a name once it was started
            _ => {}
        }
    }

    /// Under work that was started and does not go on by itself: why, and what can be done.
    fn not_going(&self, out: &mut Vec<Said>, o: &Offer, w: usize, s: Sty) {
        if self.stands(o.task) != Standing::Parts {
            return self.left(out, o.task, w, s);
        }
        // its end is told only with theirs, so what it said shows here
        if let Some(said) = &o.said {
            self.written(out, span("│", s.dim), said.is(self.lang), s.base, w, s);
        }
        let line = span(fit(&self.parts_so_far(o.task), w), s.dim);
        out.push(Said::new(span("│", s.dim), line));
        // its card below has the choices
        if !self.parts_cards().contains_key(&o.task) {
            out.push(self.under_way_row(o.task, s));
        }
    }

    /// What a crew is told besides a title: the sovereign's words, and apart from them what
    /// Theseus added (Briefing.tla `AgreedIsTold`).
    pub(super) fn agreed(&self, out: &mut Vec<Said>, brief: &Brief, w: usize, s: Sty) {
        let said = brief.said.iter().map(|q| match q.pasted {
            true => self.lang.card.said_pasted(&q.words),
            false => format!("“{}”", q.words),
        });
        self.told(out, self.lang.card.said, ("", said), w, s);
        let added = brief.added.iter().cloned();
        self.told(out, self.lang.card.added, ("• ", added), w, s);
    }

    /// Lines of a brief from one source: its name once, dim, and each line below it on `mark`,
    /// its further rows under its first letter. A bare row parts them from what is above and below.
    pub(super) fn told(
        &self,
        out: &mut Vec<Said>,
        who: &str,
        (mark, lines): (&'static str, impl Iterator<Item = String>),
        w: usize,
        s: Sty,
    ) {
        // under an opening quote there is one column, as wide as it is
        let hang = width(mark).max(1);
        let mut lines = lines.peekable();
        if lines.peek().is_none() {
            return;
        }
        if !out.last().is_some_and(Said::is_bare) {
            out.push(bare(s));
        }
        self.block(out, span("│", s.dim), who, s.dim, w, s);
        while let Some(line) = lines.next() {
            let rows = (self.wrapped.borrow_mut()).rows(&line, w.saturating_sub(hang).max(1));
            for (i, row) in rows.iter().enumerate() {
                let lead = match i {
                    0 => mark.to_owned(),
                    _ => " ".repeat(hang),
                };
                let row = vec![span(lead, s.dim), span(row.clone(), s.base)];
                out.push(Said::new(span("│", s.dim), row));
            }
            // long ones in a row would read as one
            if rows.len() > 1 && lines.peek().is_some() {
                out.push(bare(s));
            }
        }
        out.push(bare(s));
    }

    /// What starting `parts` starts, a line each and the last ones in one.
    pub(super) fn part_names(&self, task: &reader::Task, parts: &[&Part]) -> Vec<String> {
        let again = self.starts_again(parts);
        let all = again.iter().chain(parts.iter().map(|p| &p.task));
        let names = all.filter_map(|id| self.snap.task(*id)).map(|part| {
            let mut line = part.title.clone();
            if part.serves != task.serves {
                let goal = self.bundle.read(&part.serves);
                let goal = goal.map_or(part.serves.as_str(), why::title);
                line.push_str(&self.lang.card.other_goal(&goal));
            }
            if let Some(how) = self.undone_how(part.id) {
                line.push_str(&self.lang.card.starts_again(&how));
            } else if let Some(bar) = parts.iter().find(|p| p.task == part.id)
                && let Some(bar) = bar.barred
                && let (Some(bar), Some(how)) = (self.snap.task(bar), self.undone_how(bar))
            {
                line.push_str(&self.lang.card.after(&bar.title, &how));
            }
            line
        });
        let mut names: Vec<String> = names.collect();
        // its button starts them too, so they are named as well, on fewer rows
        let more = names.split_off(names.len().min(LISTED));
        names.extend((!more.is_empty()).then(|| more.join("; ")));
        names.into_iter().map(|n| format!("• {n}")).collect()
    }

    /// The parts of `work` that wait for the sovereign, and one pick that starts them all
    /// (Parts.tla `StartParts`). It names every one of them, and the goal of one that serves
    /// another than the work does.
    fn parts_card(&self, out: &mut Vec<Said>, work: TaskId, parts: &[&Part], w: usize, s: Sty) {
        let Some(task) = self.snap.task(work) else {
            return;
        };
        let head = match parts.len() {
            1 => self.lang.card.one_part(&task.title),
            n => self.lang.card.more_parts(&task.title, &n),
        };
        self.block(out, span("◇", s.red), &head, s.bold, w, s);
        for name in self.part_names(task, parts) {
            self.block(out, span("│", s.dim), &name, s.base, w, s);
        }
        let start = self.start_parts_word(parts);
        let mut choices = vec![
            (Choice::ShowParts(work), self.lang.act.show_parts),
            (Choice::Stop(work), self.lang.act.stop_it),
        ];
        if let Some(start) = &start {
            choices.insert(0, (Choice::Parts(work), start.as_str()));
        }
        out.push(self.choice_row(&choices, s));
        out.push(bare(s));
    }

    /// Work nobody is on: why, and what to do about it.
    fn left(&self, out: &mut Vec<Said>, task: TaskId, w: usize, s: Sty) {
        self.block(out, span("│", s.dim), &self.why_left(task), s.base, w, s);
        out.push(self.under_way_row(task, s));
    }

    fn under_way_row(&self, task: TaskId, s: Sty) -> Said {
        let word = |c: Choice| match c {
            Choice::Continue(_) => (c, self.lang.act.continue_it),
            Choice::ShowParts(_) => (c, self.lang.act.show_parts),
            _ => (c, self.lang.act.stop_it),
        };
        let choices: Vec<_> = self.under_way(task).into_iter().map(word).collect();
        self.choice_row(&choices, s)
    }

    /// A row of choices, the one under the cursor reversed. One that can no longer be chosen
    /// here says how else it can.
    pub(super) fn choice_row(&self, choices: &[(Choice, &str)], s: Sty) -> Said {
        self.choices_among(&self.choices(), choices, s)
    }

    /// The same, for whoever draws many: `live` is all that can be chosen now.
    fn choices_among(&self, live: &[Choice], choices: &[(Choice, &str)], s: Sty) -> Said {
        let mut spans = Vec::new();
        let mut apart = Vec::new();
        for (choice, word) in choices {
            if !live.contains(choice) {
                if let Choice::Start(task) = choice {
                    spans.push(span(self.lang.card.start_line(&task), s.dim));
                    spans.push(span("  ", s.base));
                    apart.push(false);
                }
                continue;
            }
            let here = self.chat.pick == Some(*choice);
            apart.push(here);
            let style = if here && !self.typing() {
                s.sel
            } else {
                s.button
            };
            spans.push(span(format!(" {word} "), style));
            spans.push(span("  ", s.base));
        }
        let takes = |(c, _): &&(Choice, &str)| c.takes_words() && live.contains(c);
        Said {
            picked: apart.contains(&true),
            card: choices.iter().find(takes).map(|(c, _)| c.card()),
            apart,
            ..Said::new(span("│", s.dim), spans)
        }
    }

    /// Choices with words of any length, on as many rows as they take.
    pub(super) fn choice_rows(&self, choices: &[(Choice, String)], w: usize, s: Sty) -> Vec<Said> {
        let words: Vec<String> = choices.iter().map(|(_, word)| word.clone()).collect();
        let takes = choices.iter().find(|(c, _)| c.takes_words());
        let card = takes.map(|(c, _)| c.card());
        let mut out = Vec::new();
        for row in rows_of(&words, w, 2) {
            let picked = row.iter().any(|i| self.chat.pick == Some(choices[*i].0));
            let style = |i: usize| match self.chat.pick == Some(choices[i].0) {
                true => self.cursor(s),
                false => s.base.patch(s.chosen),
            };
            // what is picked is read whole: words that need more than a row get more
            let rows: Vec<Vec<Span<'static>>> = match row[..] {
                [i] => (wrap(&words[i], w.saturating_sub(2)).into_iter())
                    .map(|part| vec![span(format!(" {part} "), style(i))])
                    .collect(),
                _ => {
                    let button = |i: &usize| {
                        let word = span(format!(" {} ", words[*i]), style(*i));
                        [word, span("  ", s.base)]
                    };
                    vec![row.iter().flat_map(button).collect()]
                }
            };
            out.extend(rows.into_iter().map(|spans| Said {
                picked,
                card,
                ..Said::new(span("│", s.dim), spans)
            }));
        }
        out
    }

    /// The box, on the last rows of `area`, and the question before yolo above it: a heavy frame,
    /// a title that says what it is for, and what is typed. `joined`: a thread comes down into its
    /// corner. Returns the cursor.
    pub(super) fn talk_box(&self, buf: &mut Buffer, area: Rect, joined: bool, s: Sty) -> Position {
        let c = &self.console;
        let line = self.box_line();
        let bh = rows_in(&line.text, line.cursor, area.width) + 2;
        let area = Rect {
            y: area.y + area.height.saturating_sub(bh),
            height: bh.min(area.height),
            ..area
        };
        let asked = |p| {
            let question = self
                .snap
                .petition(p)
                .map_or("", |p| p.question.is(self.lang));
            md::flat(question)
        };
        let (title, frame) = match c.prompt {
            Prompt::Say => (self.say_title(usize::from(area.width)), s.bold),
            Prompt::About(task) => {
                let title = (self.snap.task(task)).map_or("", |t| t.called(self.lang));
                let room = usize::from(area.width).saturating_sub(4);
                (self.crew_title(task, &md::flat(title), room), s.bold)
            }
            Prompt::Discuss(p) => (self.lang.input.discuss(&asked(p)), s.bold),
            Prompt::Answer(p) => (self.lang.input.answer(&asked(p)), s.red),
            Prompt::DiscussChange(p) => (self.lang.input.discuss(&self.change_name(p)), s.bold),
            Prompt::Reject(p) => (self.lang.input.why_not(&self.change_name(p)), s.red),
            Prompt::Change(line) => {
                let asked = self
                    .first_goal
                    .as_ref()
                    .map(|f| f.g.question(line, self.lang));
                let asked = asked.unwrap_or_else(|| line.question(self.lang));
                (format!(" {asked} "), s.bold)
            }
            Prompt::Correct(e) => {
                let log = &self.snap.log;
                let when = log
                    .iter()
                    .find(|x| x.id == e)
                    .map_or_else(|| e.to_string(), crate::reader::Entry::time);
                (self.lang.input.correct(&when), s.red)
            }
        };
        let mode = self.bridge.mode();
        // in yolo the whole box says so, unless it waits for the user's own decision
        let frame = match mode {
            Some(Mode::Yolo) if c.prompt.is_open() || matches!(c.prompt, Prompt::Discuss(_)) => {
                mode::style(self.palette, self.mode, Mode::Yolo)
            }
            _ => frame,
        };
        let mut hint = match c.prompt {
            Prompt::Say if self.keeps_nothing() => {
                let why = self.ground.now.as_ref().map_or("", |t| t.brief(self.lang));
                self.lang.input.not_kept(&why)
            }
            Prompt::Say if self.at_home() => self.lang.input.type_here.to_owned(),
            Prompt::Say if self.first_goal_hint().is_some() => {
                self.first_goal_hint().unwrap_or_default().to_owned()
            }
            Prompt::Say if self.first_goal.is_none() && self.is_blank() && !self.talks() => {
                self.lang.input.first_goal.to_owned()
            }
            Prompt::Say if self.unread().is_some() && self.blocked().is_some() => {
                self.lang.input.unread.to_owned()
            }
            Prompt::Say if self.blocked().is_some() => {
                let how = match self.view {
                    View::Chat => "Enter",
                    _ => "/models",
                };
                self.lang.input.no_model(&how)
            }
            Prompt::Say if area.width < 48 => self.lang.input.short.to_owned(),
            Prompt::Say if self.crews_at_work() > 0 => self.lang.input.go_on.to_owned(),
            Prompt::Say => self.lang.input.usual.to_owned(),
            Prompt::About(_) => self.lang.input.about_work.to_owned(),
            Prompt::Discuss(_) | Prompt::DiscussChange(_) => self.lang.input.about_it.to_owned(),
            Prompt::Answer(_) => self.lang.input.type_answer.to_owned(),
            Prompt::Reject(_) => self.lang.input.what_wrong.to_owned(),
            Prompt::Change(_) => self.lang.input.new_words.to_owned(),
            Prompt::Correct(_) => self.lang.input.should_say.to_owned(),
        };
        let aside = self.drafts.keys().filter(|p| **p != Prompt::Say).count();
        if aside > 0 && c.prompt == Prompt::Say {
            hint.push_str(&self.lang.input.drafts(aside));
        }
        let act = self.at_home() || !c.prompt.is_open();
        let field = Field {
            title: &title,
            frame,
            joined,
            lead: if act { s.red } else { s.base },
            text: &self.box_line().text,
            cursor: self.box_line().cursor,
            hint: &hint,
            foot: self.standing(usize::from(area.width).saturating_sub(self.mode_width()), s),
        };
        let at = self.field(buf, area, &field, s);
        self.command_list(buf, area, s);
        self.ask_before_yolo_at(buf, area, s);
        at
    }

    /// How many pieces of work somebody is on.
    fn crews_at_work(&self) -> usize {
        let works = self.underway.works();
        works.filter(|w| w.task.is_some() && w.goes()).count()
    }

    /// The title of the box that talks to Theseus. While work goes on it says that this is beside
    /// the talk, and once a question waits, that: nothing else ever has to be waited for.
    fn say_title(&self, w: usize) -> String {
        let t = &self.lang.input;
        let asks = self.underway.asks.iter().filter(|a| !a.change).count();
        let more = match (asks, self.crews_at_work()) {
            (0, 0) => return t.say.to_owned(),
            (0, n) => t.say_beside(n),
            (n, _) => t.say_asked(n),
        };
        // half of it would say something else
        match width(&more) + 4 <= w {
            true => more,
            false => t.say.to_owned(),
        }
    }

    /// What the mode's name takes of a box's lower edge.
    pub(super) fn mode_width(&self) -> usize {
        self.bridge.mode().map_or(0, |m| m.as_str().len() + 3)
    }

    /// The mode on the lower edge of the box: its name always, and where there is room that the
    /// shield is up, what the mode means and the key that changes it.
    fn mode_line(&self, buf: &mut Buffer, (x, y): (u16, u16), room: usize, dim: Style) {
        let Some(m) = self.bridge.mode() else {
            return;
        };
        let look = mode::style(self.palette, self.mode, m);
        let name = format!(" {m} ");
        buf.set_stringn(x, y, &name, room, look);
        let mut used = width(&name);
        let shield = (self.bridge.shield()).then(|| format!("· {} ", self.lang.shield.marker));
        let means = [
            format!("· {} ", mode::word(m, self.lang)),
            "· Shift+Tab ".to_owned(),
        ];
        for more in shield.into_iter().chain(means) {
            if used + width(&more) > room {
                break;
            }
            buf.set_string(x + used as u16, y, &more, dim);
            used += width(&more);
        }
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
        // red words do not read on the box: the flag and the frame say act now
        let words = title.trim_start_matches(" ⚑");
        let x = area.x + 2 + (width(&title) - width(words)) as u16;
        buf.set_string(x, area.y, words, panel(s.bold));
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
        self.mode_line(buf, (area.x + 2, end), usize::from(x - area.x - 2), dim);
        for y in area.y + 1..end {
            buf.set_string(area.x, y, "┃", frame);
            buf.set_string(area.x + area.width - 1, y, "┃", frame);
        }
        buf.set_string(area.x + 2, area.y + 1, "›", panel(field.lead));
        let room = w.saturating_sub(6).max(1);
        let (rows, (cy, cx)) = typed(field.text, field.cursor, room);
        // words the engine is taking are on their way
        let ink = match self.sending && self.ahead.is_none() {
            true => dim,
            false => base,
        };
        for (i, row) in rows.iter().enumerate() {
            let (x, y) = (area.x + 4, area.y + 1 + i as u16);
            buf.set_stringn(x, y, spaced(row), room, ink);
            for word in row.split(' ').filter(|w| is_tag(w)) {
                let from = word.as_ptr() as usize - row.as_ptr() as usize;
                let left = width(&row[..from]).min(room);
                let x = x + left as u16;
                buf.set_stringn(x, y, spaced(word), room - left, panel(s.bold));
            }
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

    /// The commands that match what is typed, as rows of `w` columns: which of them it is, its
    /// name and what it does. The one under the cursor says that in full.
    fn command_rows(&self, w: usize) -> Vec<(usize, &str, String)> {
        let list = self.commands();
        let at = self.command.min(list.len().saturating_sub(1));
        let max = w.saturating_sub(name_columns(&list) + 1);
        let mut rows = Vec::new();
        for (i, (name, what)) in list.into_iter().enumerate() {
            let parts = if i == at {
                wrap(what, max)
            } else {
                vec![fit(what, max)]
            };
            for (k, part) in parts.into_iter().enumerate() {
                rows.push((i, if k == 0 { name } else { "" }, part));
            }
        }
        rows
    }

    /// The list of those commands, on top of the box. What lies behind their rows is blanked, so
    /// that nothing sticks out beside them. When there is no room for all, the last row says how
    /// many more there are.
    fn command_list(&self, buf: &mut Buffer, below: Rect, s: Sty) {
        let list = self.commands();
        let room = usize::from(below.y - buf.area.y);
        if list.is_empty() || room == 0 {
            return;
        }
        let at = self.command.min(list.len() - 1);
        let names = name_columns(&list);
        let w = usize::from(below.width);
        let bg = self.ink().surface;
        let rows = self.command_rows(w);
        let unlisted = self.commands_unlisted();
        let cut = rows.len() + usize::from(unlisted > 0) > room && room > 1;
        let foot = cut || unlisted > 0 && room > 1;
        let h = rows.len().min(if foot { room - 1 } else { room });
        let end = rows.iter().rposition(|r| r.0 == at).unwrap_or(0) + 1;
        let skip = end.saturating_sub(h);
        let top = below.y - h as u16 - u16::from(foot);
        for y in top..below.y {
            let all = " ".repeat(usize::from(buf.area.width));
            buf.set_string(buf.area.x, y, all, s.base);
        }
        for (y, (i, name, what)) in (top..).zip(rows.iter().skip(skip).take(h)) {
            let (name_st, what_st) = if *i == at {
                (s.sel.add_modifier(Modifier::BOLD), s.sel)
            } else {
                (s.bold.bg(bg), s.dim.bg(bg))
            };
            let line = format!("  {}{what}", cell(name, names - 2));
            buf.set_string(below.x, y, cell(&line, w), what_st);
            buf.set_stringn(below.x + 2, y, name, w.saturating_sub(2), name_st);
        }
        if foot {
            let seen = |i: usize| (skip..skip + h).any(|r| rows[r].0 == i);
            let up = (0..list.len()).take_while(|i| !seen(*i)).count();
            let down = (0..list.len()).rev().take_while(|i| !seen(*i)).count();
            let mut more = Vec::new();
            if up > 0 {
                more.push(self.lang.input.up(&up));
            }
            if down > 0 {
                more.push(self.lang.input.down(&down));
            }
            if unlisted > 0 {
                more.push(self.lang.input.to_find(&unlisted));
            }
            let line = cell(&format!("  {}", more.join("   ")), w);
            buf.set_string(below.x, below.y - 1, line, s.dim.bg(bg));
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Cell;
    use ratatui::layout::Size;
    use ratatui_image::picker::{Picker, ProtocolType};

    use super::*;
    use crate::underway::tests::Ship;

    #[test]
    fn in_tmux_a_picture_takes_the_cursor_along() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 9, 2));
        buf[(3, 0)].set_symbol("\x1bPtmux;picture");
        in_place(&mut buf, (3, 0));
        in_place(&mut buf, (3, 1));
        assert_eq!(
            buf[(3, 0)].symbol(),
            "\x1b7\x1b[49m\x1b[X\x1b8\x1bPtmux;picture"
        );
        assert_eq!(buf[(3, 1)].symbol(), " ");
    }

    #[test]
    fn of_pictures_side_by_side_each_is_drawn_as_far_as_it_is_in_sight() {
        let tui = Ship::new().bridge();
        let s = Sty::new(tui.ink(), Lang::En);
        for kind in [
            ProtocolType::Kitty,
            ProtocolType::Sixel,
            ProtocolType::Iterm2,
        ] {
            let mut picker = Picker::halfblocks();
            picker.set_protocol_type(kind);
            // no two of its rows look the same
            let picture = |cols: u16, rows: u16| {
                let (w, h) = (u32::from(cols) * 10, u32::from(rows) * 20);
                let img = image::GrayImage::from_fn(w, h, |_, y| image::Luma([y as u8]));
                let made = SlicedProtocol::new(&picker, img.into(), Some(Size::new(cols, rows)));
                let shown = Shown::Pixels(Rc::new(made.unwrap()));
                let top = edge(&shown, None);
                (shown, top)
            };
            let mut rows = Vec::new();
            let mut hang = |line: Line<'static>| {
                let spans = [vec!["– ".into()], line.spans].concat();
                Said::new(span("│", s.dim), spans)
            };
            framed(&mut rows, &[picture(4, 2), picture(3, 4)], 2, s, &mut hang);
            let draw = |rows: &[Said]| {
                let mut buf = Buffer::empty(Rect::new(0, 0, 18, 6));
                let area = buf.area;
                tui.hang(&mut buf, area, &rows.iter().collect::<Vec<_>>());
                buf
            };
            let seen = |buf: &Buffer| -> Vec<String> {
                let cell = |c: &Cell| match c.diff_option {
                    CellDiffOption::None => c.symbol().to_owned(),
                    _ => "#".to_owned(), // the terminal is sent a picture there
                };
                let rows = buf.content.chunks(18);
                rows.map(|row| row.iter().map(cell).collect()).collect()
            };
            let whole = draw(&rows);
            assert_eq!(
                seen(&whole),
                [
                    "│  – ┌────┐ ┌───┐ ",
                    "│  – │####│ │###│ ",
                    "│  – │####│ │###│ ",
                    "│  – └────┘ │###│ ",
                    "│  –        │###│ ",
                    "│  –        └───┘ ",
                ],
                "{kind:?}"
            );
            // the upper edges are out of sight, a row of each picture, and the end of the higher
            let part = draw(&rows[2..4]);
            assert_eq!(
                seen(&part)[..3],
                [
                    "│  – │####│ │###│ ",
                    "│  – └────┘ │###│ ",
                    "                  "
                ],
                "{kind:?}"
            );
            match kind {
                // one cell has all of a picture that is in sight, and it is sent once
                ProtocolType::Sixel => {
                    let sent = part.content.iter().filter(|c| c.symbol().contains('\x1b'));
                    assert_eq!(sent.count(), 2);
                }
                _ => assert_eq!(part.content[..36], whole.content[36..72], "{kind:?}"),
            }
        }
    }

    #[test]
    fn the_box_shows_line_breaks_and_tabs() {
        let (rows, at) = typed("if x:\n\ty\n", 8, 20);
        assert_eq!(rows, ["if x:", "    y", ""]);
        assert_eq!(at, (1, 5));
        // on the break itself, and at the end
        assert_eq!(typed("ab\ncd", 2, 20).1, (0, 2));
        assert_eq!(typed("ab\n", 3, 20).1, (1, 0));
        // a tab goes to its stop, not a fixed way
        assert_eq!(typed("a\tb", 2, 20).1, (0, 4));
        // an emoji of several parts takes the columns of one, and a row never ends inside it
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        assert_eq!(typed(family, 5, 20).1, (0, 2));
        let (rows, at) = typed(&family.repeat(3), 15, 5);
        assert_eq!((rows, at), (vec![family.repeat(2), family.into()], (1, 2)));
        assert_eq!(wrap("a\tb\n\tc", 20), ["a   b", "    c"]);
    }

    #[test]
    fn the_box_breaks_rows_and_keeps_the_cursor_in_sight() {
        assert_eq!(typed("", 0, 5), (vec![String::new()], (0, 0)));
        let (rows, at) = typed("abcdefg", 7, 5);
        assert_eq!(rows, ["abcde", "fg"]);
        assert_eq!(at, (1, 2));
        // a full row puts the cursor on the next
        assert_eq!(typed("abcde", 5, 5).1, (1, 0));
        // rows break between words, and the cursor goes with its word
        let (rows, at) = typed("abc defg", 8, 5);
        assert_eq!(rows, ["abc ", "defg"]);
        assert_eq!(at, (1, 4));
        assert_eq!(typed("abc defg", 4, 5).1, (1, 0));
        assert_eq!(typed("abc defg", 3, 5).1, (0, 3));
        // the space after a full row hangs beside it
        let (rows, at) = typed("abcde fg", 5, 5);
        assert_eq!(rows, ["abcde ", "fg"]);
        assert_eq!(at, (0, 5));
        assert_eq!(typed("abcde ", 6, 5).1, (1, 0));
        // Korean breaks between words too, two columns a letter (non-ASCII on purpose)
        let (rows, at) = typed("라벨을 먼저 살펴", 7, 9);
        assert_eq!(rows, ["라벨을 ", "먼저 살펴"]);
        assert_eq!(at, (1, 5));
        // a line break begins a row, and a tab reaches to the next fourth column
        let (rows, at) = typed("a\n\tb\n", 5, 9);
        assert_eq!(rows, ["a", "    b", ""]);
        assert_eq!(at, (2, 0));
        assert_eq!(typed("a\n\tb\n", 1, 9).1, (0, 1));
        assert_eq!(typed("a\n\tb\n", 3, 9).1, (1, 4));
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

    #[test]
    fn a_row_is_found_again_by_what_it_is_a_row_of() {
        let line = |n| Spot::Line(n);
        let was = [(line(1), 0), (line(2), 6), (line(3), 9), (line(4), 12)];
        // the first is four rows shorter
        let now = [(line(1), 0), (line(2), 2), (line(3), 5), (line(4), 8)];
        assert_eq!([6, 7, 13].map(|row| moved(&was, &now, 12, row)), [2, 3, 9]);
        // whoever read what became shorter stays there
        assert_eq!(moved(&was, &now, 12, 5), 1);
        // and what followed takes the place of what is gone
        let now = [(line(1), 0), (line(4), 6)];
        assert_eq!(moved(&was, &now, 10, 7), 6);
        assert_eq!(moved(&[], &now, 10, 7), 7, "nothing was drawn yet");
        let greeted = [(line(1), 3)];
        assert_eq!([0, 2].map(|row| moved(&greeted, &greeted, 9, row)), [0, 2]);
    }

    #[test]
    fn a_talk_that_grows_above_while_a_page_goes_by_is_drawn() {
        let ship = Ship::new();
        for n in 0..9 {
            ship.l.say(ship.talk, &format!("Word {n}"), None).unwrap();
        }
        let mut tui = ship.bridge();
        tui.motion = true;
        let mut term = Terminal::new(TestBackend::new(80, 20)).unwrap();
        let mut draw = |tui: &mut Tui| {
            term.draw(|f| tui.render(f)).unwrap();
        };
        draw(&mut tui);
        // a page up, and what is on top there stands further down by now
        tui.chat.top = Some(1);
        let last = tui.chat.spots.last().unwrap().0;
        tui.chat.spots = vec![(last, 0)];
        draw(&mut tui);
        assert!(tui.chat.seen + tui.chat.height <= tui.chat.rows);
    }

    #[test]
    fn a_long_text_is_wrapped_once_while_it_is_on_screen() {
        let mut kept = Wrapped::default();
        let text = "The issues pile up. ".repeat(1000);
        let first = kept.rows(&text, 80);
        assert_eq!(*first, wrap(&text, 80));
        kept.sweep();
        assert!(Rc::ptr_eq(&first, &kept.rows(&text, 80)));
        assert_eq!(*kept.rows(&text, 40), wrap(&text, 40));
        kept.sweep();
        kept.rows(&text, 40);
        kept.sweep();
        assert_eq!(
            kept.0.values().map(Vec::len).sum::<usize>(),
            1,
            "the width before is let go"
        );
        kept.rows("Short", 40);
        assert_eq!(kept.0.values().map(Vec::len).sum::<usize>(), 1);
    }
}
