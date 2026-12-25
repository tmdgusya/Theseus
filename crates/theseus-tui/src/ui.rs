//! Drawing. Three colours: the background, ink (and ink dimmed toward the background), and the red
//! thread, which on work screens means "act now": a petition, a failure, a broken thread, a
//! correction. States read as block density: █ active · ▒ review or waiting · ░ done · ✗ failed,
//! and a settled concept carries no mark. The box is the brightest thing on every screen, so the
//! row under the cursor is only raised and bold; reverse video is for what is as small as a word:
//! the button, the command or the citation Enter acts on. What is chosen but not under the
//! cursor sits on the surface colour, bold; code lies on it too, plain.

mod acts;
pub(crate) mod chat;
mod code;
mod first_goal;
mod fonts;
mod md;
mod models;
mod proposals;
mod question;
mod sheet;
mod work;

use std::collections::BTreeSet;

use ratatui::Frame;
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use theseus_canon::Concept;
use theseus_ledger::{EntryId, Origin, PetitionId, Ref, Status, TaskStatus, disguises};
use unicode_segmentation::UnicodeSegmentation;

use crate::app::{
    self, Choice, DeckKey, Fresh, Prompt, Speaker, Tui, VIEWS, View, WorldKey, world_key,
};
use crate::art::{self, Ink};
use crate::entry::TAB;
use crate::model::{self, Item, Node, ThreadRow, WorldRow};
use crate::reader::{self, Cite, Exec, Health, Signer, Task, Watch};
use crate::record;
use crate::when;
use crate::why::{self, Mark};

#[derive(Clone, Copy)]
struct Sty {
    base: Style,
    dim: Style,
    red: Style,
    /// The cursor on something small: the button or the citation Enter acts on.
    sel: Style,
    /// The cursor's row in a list.
    row: Style,
    /// Something that can be pressed, and the active tab.
    button: Style,
    /// Chosen but not the cursor: the watch on show, a row while something is being typed. A
    /// patch, so the text keeps its own colour.
    chosen: Style,
    bold: Style,
    /// The header flag while a petition is new.
    flash: Style,
    thread: Color,
    surface: Color,
}

impl Sty {
    fn new(ink: Ink) -> Sty {
        let base = Style::new().fg(ink.ink).bg(ink.bg);
        Sty {
            base,
            dim: base.fg(ink.dim),
            red: base.fg(ink.thread),
            sel: Style::new().fg(ink.bg).bg(ink.ink),
            row: Style::new()
                .fg(ink.ink)
                .bg(ink.raised)
                .add_modifier(Modifier::BOLD),
            button: base.bg(ink.raised).add_modifier(Modifier::BOLD),
            chosen: Style::new().bg(ink.surface).add_modifier(Modifier::BOLD),
            bold: base.add_modifier(Modifier::BOLD),
            flash: Style::new()
                .fg(ink.bg)
                .bg(ink.thread)
                .add_modifier(Modifier::BOLD),
            thread: ink.thread,
            surface: ink.surface,
        }
    }
}

/// Fewer rows than this, and the header leaves out today's spend.
const TALL: u16 = 20;
/// Widest the views get: past it the two panes lie too far apart to read as one.
const STAGE: u16 = 148;

/// Where the views are drawn: from the column of the box, to the right as far as there is room.
/// A narrow terminal has no column to spare.
fn stage(area: Rect) -> Rect {
    if area.width < 60 {
        return area;
    }
    let x = chat::column(area).x;
    Rect {
        x,
        width: (area.x + area.width - x).min(STAGE),
        ..area
    }
}

/// A line, and whether it carries the mark (the cursor, or the chosen row).
type Row = (Line<'static>, bool);

fn span(text: impl Into<String>, style: Style) -> Span<'static> {
    Span::styled(text.into(), style)
}

/// How many columns `s` takes in the frame: letter by letter, as they are put there. Some take
/// more that way than as a whole, and control characters are left out.
pub(crate) fn width(s: &str) -> usize {
    if s.is_ascii() {
        return s.bytes().filter(|b| !b.is_ascii_control()).count();
    }
    let one = |g: &str| match g.contains(char::is_control) {
        true => 0,
        false => usize::from(g.cell_width()),
    };
    s.graphemes(true).map(one).sum()
}

/// Leaves out of a frame what a terminal would obey instead of show, wherever it came from: a
/// title turned around would read as another one. Links are the TUI's own.
fn undisguise(buf: &mut Buffer) {
    for cell in &mut buf.content {
        let symbol = cell.symbol();
        if symbol.is_ascii() || !symbol.contains(disguises) {
            continue;
        }
        let link = symbol.starts_with('\u{1b}');
        let plain: String = symbol
            .chars()
            .filter_map(|c| match c {
                '\u{2028}' | '\u{2029}' => Some(' '),
                c if link && c.is_control() => Some(c),
                c => (!disguises(c)).then_some(c),
            })
            .collect();
        cell.set_symbol(if plain.is_empty() { " " } else { &plain });
    }
}

/// `text` cut to `max` columns, with `…` when cut.
fn fit(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut w = 0;
    for ch in text.graphemes(true) {
        let cw = width(ch);
        if w + cw + 1 > max {
            break;
        }
        out.push_str(ch);
        w += cw;
    }
    out.push('…');
    out
}

/// A title cut to `max` columns: at its ` — ` subtitle when the name alone fits, else with `…`.
fn fit_title(text: &str, max: usize) -> String {
    match text.split_once(" — ") {
        Some((name, _)) if width(text) > max && width(name) <= max => name.to_owned(),
        _ => fit(text, max),
    }
}

/// `text` cut or padded to exactly `n` columns.
fn cell(text: &str, n: usize) -> String {
    let t = fit(text, n);
    let pad = n.saturating_sub(width(&t));
    format!("{t}{}", " ".repeat(pad))
}

/// `spans` cut to `max` columns, with `…` where cut.
fn clip(spans: Vec<Span<'static>>, max: usize) -> Line<'static> {
    let mut out = Vec::new();
    let mut used = 0;
    for sp in spans {
        let w = width(&sp.content);
        if used + w <= max {
            used += w;
            out.push(sp);
            continue;
        }
        if max > used {
            out.push(span(fit(&sp.content, max - used), sp.style));
        }
        break;
    }
    Line::from(out)
}

/// `line` with its tabs as spaces up to the next tab stop.
fn untab(line: &str) -> String {
    let (mut out, mut w) = (String::with_capacity(line.len()), 0);
    for ch in line.graphemes(true) {
        if ch == "\t" {
            let n = TAB - w % TAB;
            out.extend(std::iter::repeat_n(' ', n));
            w += n;
        } else {
            out.push_str(ch);
            w += width(ch);
        }
    }
    out
}

/// Greedy wrap by columns, breaking at spaces when it can and anywhere when it must.
fn wrap(text: &str, max: usize) -> Vec<String> {
    let max = max.max(4);
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let para = untab(para);
        let mut line = String::new();
        let mut w = 0;
        for word in para.split_inclusive(' ') {
            let ww = width(word);
            if w + ww > max && !line.is_empty() && ww <= max {
                lines.push(line.trim_end().to_owned());
                line.clear();
                w = 0;
            }
            // what is one character to a person stays whole and is measured whole
            for ch in word.graphemes(true) {
                let cw = width(ch);
                if w + cw > max {
                    lines.push(line.trim_end().to_owned());
                    line.clear();
                    w = 0;
                }
                line.push_str(ch);
                w += cw;
            }
        }
        lines.push(line.trim_end().to_owned());
    }
    lines
}

/// `12m`, `3h 05m`, `2d 4h`: an elapsed time in a few columns.
fn elapsed(secs: i64) -> String {
    match secs.max(0) / 60 {
        0 => "<1m".into(),
        m if m < 60 => format!("{m}m"),
        m if m < 24 * 60 => format!("{}h {:02}m", m / 60, m % 60),
        m => format!("{}d {}h", m / (24 * 60), m % (24 * 60) / 60),
    }
}

/// `line` cut to `max` columns, with `…` where cut.
fn ellipsize(line: &Line<'static>, max: usize) -> Line<'static> {
    if line.width() <= max {
        line.clone()
    } else {
        clip(line.spans.clone(), max)
    }
}

fn put(buf: &mut Buffer, area: Rect, dy: u16, line: &Line<'static>) {
    if dy < area.height {
        let line = ellipsize(line, usize::from(area.width));
        buf.set_line(area.x, area.y + dy, &line, area.width);
    }
}

fn rule(buf: &mut Buffer, area: Rect, y: u16, style: Style) {
    buf.set_string(area.x, y, "─".repeat(usize::from(area.width)), style);
}

fn divider(buf: &mut Buffer, area: Rect, x: u16, s: Sty) {
    for y in area.y..area.y + area.height {
        buf.set_string(x, y, "│", s.dim);
    }
}

/// Draws `rows` into `area`, scrolled so the marked rows show: all of them, or the last ones when
/// they do not fit, since what can be pressed comes last. Marked rows take `mark`, and a red
/// glyph keeps its red under it. What has a background of its own, a button, keeps it.
fn list(buf: &mut Buffer, area: Rect, rows: &[Row], mark: Style, s: Sty) {
    list_with(buf, area, rows, 0, mark, s);
}

/// The same, with the `below` rows under the marked ones in sight too.
fn list_with(buf: &mut Buffer, area: Rect, rows: &[Row], below: usize, mark: Style, s: Sty) {
    let h = usize::from(area.height);
    let at = rows.iter().position(|(_, m)| *m).unwrap_or(0);
    let end = rows.iter().rposition(|(_, m)| *m).unwrap_or(at) + below;
    let mut top = at.saturating_sub(h.saturating_sub(1).min(h * 2 / 3));
    if end >= top + h {
        top = (end + 1).saturating_sub(h);
    }
    for (i, (line, marked)) in rows.iter().skip(top).take(h).enumerate() {
        let y = area.y + i as u16;
        buf.set_line(
            area.x,
            y,
            &ellipsize(line, usize::from(area.width)),
            area.width,
        );
        if *marked {
            for x in area.x..area.x + area.width {
                if let Some(c) = buf.cell_mut((x, y))
                    && Some(c.bg) == s.base.bg
                {
                    // red words would not read on the raised row; the glyph says it
                    let red = c.fg == s.thread && !c.symbol().starts_with(char::is_alphanumeric);
                    c.set_style(mark);
                    if red {
                        c.fg = s.thread;
                    }
                }
            }
        }
    }
}

/// The width of a list beside its detail: what its rows need, from `least` to `most`.
fn pane(need: usize, least: u16, most: u16) -> u16 {
    (need as u16).clamp(least, most.max(least))
}

/// The concept a Task on the tree hangs from, when it does not serve a goal itself.
fn via(concept: &str) -> String {
    format!(" · via {}", fit(concept, 18))
}

/// Text beside a list. When it is longer than the pane, the last row says how to read it all.
fn reading(buf: &mut Buffer, area: Rect, rows: Vec<Line<'static>>, s: Sty) {
    let h = usize::from(area.height);
    let cut = rows.len() > h;
    let kept = if cut { h.saturating_sub(1) } else { h };
    let more = rows.len() - kept.min(rows.len());
    for (i, line) in rows.into_iter().take(kept).enumerate() {
        put(buf, area, i as u16, &line);
    }
    if cut {
        let said = format!("↓ {more} more · PgDn reads all");
        put(buf, area, kept as u16, &Line::from(span(said, s.dim)));
    }
}

/// Lines that carry no mark.
fn plain(lines: Vec<Line<'static>>) -> Vec<Row> {
    lines.into_iter().map(|l| (l, false)).collect()
}

/// `key label` pairs: the key in bold ink, what it does dimmed.
fn keys_line(pairs: &[(String, String)], s: Sty) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    for (i, (key, label)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push(span("  ", s.base));
        }
        out.push(span(key.clone(), s.bold));
        out.push(span(format!(" {label}"), s.dim));
    }
    out
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, l)| ((*k).to_owned(), (*l).to_owned()))
        .collect()
}

/// A concept's mark: a draft wants review; a settled concept carries none.
fn status_glyph(c: &Concept) -> &'static str {
    match c.status {
        Some(theseus_canon::Status::Stable) => " ",
        Some(theseus_canon::Status::Draft) => "▒",
        Some(theseus_canon::Status::Deprecated) => "░",
        None => "·",
    }
}

fn task_glyph(t: &Task) -> &'static str {
    match t.status {
        _ if t.was_stopped() => "░",
        TaskStatus::Active => "█",
        TaskStatus::Proposed | TaskStatus::Partial | TaskStatus::Blocked => "▒",
        TaskStatus::Done => "░",
        TaskStatus::Failed => "✗",
    }
}

/// `role (model)` → `role · model`, the way the logbook signs.
fn signature(signer: &Signer) -> String {
    match signer {
        Signer::Captain => "— Theseus".into(),
        Signer::Crew(s) => match s.strip_suffix(')').and_then(|s| s.split_once(" (")) {
            Some((role, model)) => format!("— {role} · {model}"),
            None => format!("— {s}"),
        },
    }
}

/// Why lines, wrapped to `max` columns, each led by `lead`. The thread's knots are dim; only a
/// break in it is red.
fn why_rows(lines: &[why::Line], lead: &str, max: usize, s: Sty) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for l in lines {
        let pad = "  ".repeat(usize::from(l.depth));
        let (glyph, gstyle, tstyle) = match l.mark {
            Mark::Told(glyph) => (glyph, s.dim, s.base),
            Mark::Records => ("", s.dim, s.dim),
            Mark::Head | Mark::Field => ("", s.base, s.base),
            Mark::Hop => ("◀ ", s.dim, s.base),
            Mark::Task | Mark::Vision => ("◀ ", s.dim, s.bold),
            Mark::Broken => ("✗ ", s.red, s.red),
            Mark::Overrun => ("", s.base, s.red),
        };
        if l.mark == Mark::Records {
            out.push(Line::from(span(lead.to_owned(), s.dim)));
        }
        let label = if l.label.is_empty() {
            String::new()
        } else {
            format!("{:<9}", l.label)
        };
        let tail = if l.mark == Mark::Vision { " ✓" } else { "" };
        let room = max
            .saturating_sub(width(lead) + pad.len() + width(glyph) + width(&label))
            .max(8);
        for (i, part) in wrap(&format!("{}{tail}", l.text), room)
            .into_iter()
            .enumerate()
        {
            let mut spans = vec![span(lead.to_owned(), s.dim), span(pad.clone(), s.base)];
            if i == 0 {
                spans.push(span(glyph, gstyle));
                spans.push(span(label.clone(), s.dim));
            } else {
                spans.push(span(" ".repeat(width(glyph) + width(&label)), s.base));
            }
            spans.push(span(part, tstyle));
            out.push(Line::from(spans));
        }
    }
    out
}

impl Tui {
    pub fn render(&mut self, f: &mut Frame) {
        self.drawn();
        self.shown.borrow_mut().clear();
        let area = f.area();
        let ink = self.ink();
        let s = Sty::new(ink);
        let buf = f.buffer_mut();
        buf.set_style(area, s.base);
        self.chat.hidden = false;
        if self.chat.pick.is_some_and(|p| !self.choices().contains(&p)) {
            // what it was on is not there to pick any more
            self.chat.pick = None;
        }
        self.small = area.height < 12 || area.width < 40;
        if self.small {
            buf.set_string(
                area.x,
                area.y,
                fit(
                    "theseus: window too small (40×12 or larger)",
                    usize::from(area.width),
                ),
                s.dim,
            );
            return;
        }
        // what is above the footer, and one row for it: a long notice pushes the rest up
        let whole = area;
        let low = (self.notice_lines(area).len() as u16).max(1);
        let area = Rect {
            height: area.height - (low - 1),
            ..area
        };
        let cursor = if self.connect.is_open() {
            self.models(buf, area, s)
        } else if self.at_home() {
            self.home(buf, area, s)
        } else {
            let bh = self.box_height(area);
            let top = self.top(buf, area, s);
            let body = Rect {
                y: top,
                height: area.height - (top - area.y) - 1 - bh,
                ..stage(area)
            };
            match self.view {
                View::Chat => {}
                _ if self.sheet().is_some() => self.sheet_view(buf, body, s),
                View::World => self.world_view(buf, body, s),
                View::Thread => self.thread_view(buf, body, s),
                View::Deck => self.deck_view(buf, body, s),
                View::Log => self.log_view(buf, body, s),
            }
            if self.view == View::Chat {
                let body = Rect {
                    x: area.x,
                    width: area.width,
                    ..body
                };
                self.conversation(buf, body, bh, s)
            } else {
                let under = Rect {
                    y: body.y + body.height,
                    height: bh,
                    ..chat::column(area)
                };
                self.talk_box(buf, under, false, s)
            }
        };
        // last: what its keys do hangs on what was just laid out
        self.footer(buf, whole, s);
        undisguise(buf);
        f.set_cursor_position(cursor);
    }

    /// What stands on top of every screen but the opening one: the header and a rule. Returns the
    /// row under them.
    fn top(&mut self, buf: &mut Buffer, area: Rect, s: Sty) -> u16 {
        let short = area.height < TALL || self.snap.today.is_none();
        let header = Rect {
            height: if short { 2 } else { 3 },
            ..chat::column(area)
        };
        self.header(buf, header, s);
        let under = area.y + header.height;
        rule(buf, area, under, s.dim);
        under + 1
    }

    /// The look of the button or citation under the cursor: reversed while the keys move it,
    /// chosen while something is being typed.
    fn cursor(&self, s: Sty) -> Style {
        if !self.typing() { s.sel } else { s.chosen }
    }

    /// The look of the list's row under the cursor: raised, so that the box stays brighter.
    fn at(&self, s: Sty) -> Style {
        if !self.typing() { s.row } else { s.chosen }
    }

    fn world_title(&self) -> String {
        self.bundle
            .concepts()
            .find(|c| c.is_type("World"))
            .and_then(|c| c.title.clone())
            // the page cannot be read now: it is still the same World
            .or_else(|| self.titled.clone().filter(|_| self.world_page_broken()))
            .or_else(|| self.project.clone())
            .unwrap_or_else(|| {
                self.bundle
                    .root()
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            })
    }

    /// What is wrong with the records, if anything is.
    fn trouble(&self, s: Sty) -> Option<Line<'static>> {
        let mut out = Vec::new();
        match &self.reader.health {
            Health::Ok => {}
            // nothing was started yet: the views say so themselves
            Health::Missing => {}
            Health::Error(e) => {
                out.push(span(format!("the records cannot be read: {e}   "), s.red))
            }
        }
        if let Some(e) = &self.world_error {
            out.push(span(format!("the World cannot be read: {e}"), s.red));
        }
        if let Some(first) = self.broken.first() {
            let more = match self.broken.len() - 1 {
                0 => String::new(),
                n => format!(" (and {n} more)"),
            };
            out.push(span(format!("⚑ {first}{more}"), s.red));
        }
        (!out.is_empty()).then(|| Line::from(out))
    }

    /// The project, what is being worked on (or what is wrong with the records), what works and
    /// what needs you; the views; today's spend, where there is room. The oars move only while a
    /// crew rows.
    fn header(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let w = usize::from(area.width);
        let mut state = Vec::new();
        let working = self.working();
        if working > 0 {
            state.push(span(format!("{} {working} working", self.oars()), s.dim));
        }
        let open = self.needs_you();
        if open > 0 {
            let asked = self.snap.open_petitions().map(|p| Fresh::Petition(p.id));
            let proposed = self.snap.proposals.iter().map(|p| Fresh::Proposal(p.id));
            let new = asked.chain(proposed).any(|f| self.mark(f).is_some());
            if working > 0 {
                state.push(span("   ", s.base));
            }
            state.push(span(
                format!("⚑ {open} {}", needs(open)),
                if new { s.flash } else { s.red },
            ));
        }
        let spent = area.height < 3 && self.snap.today.as_ref().is_some_and(over);
        if spent && state.is_empty() {
            state.push(span("budget ran out", s.red));
        }
        let state = Line::from(state);
        let left = w.saturating_sub(state.width() + 2);
        let name = self.project.clone().unwrap_or_else(|| self.world_title());
        let mut top = vec![span(name, s.bold)];
        let room = left.saturating_sub(width(&top[0].content) + 3);
        if let Some(wrong) = self.trouble(s) {
            top.push(span("   ", s.base));
            top.extend(wrong.spans);
        } else if room >= 12
            && let Some(work) = self.in_hand(s, room)
        {
            top.push(span(" · ", s.dim));
            top.extend(work.spans);
        }
        put(buf, area, 0, &clip(top, left));
        let sw = state.width() as u16;
        buf.set_line(area.x + area.width.saturating_sub(sw), area.y, &state, sw);

        let pad = if w < 56 { "" } else { " " };
        let mut tabs = Vec::new();
        for v in VIEWS {
            let style = if v == self.view { s.button } else { s.dim };
            let news = if v == View::Chat && self.unread {
                " •"
            } else {
                ""
            };
            tabs.push(span(format!("{pad}{}{news}{pad}", v.name()), style));
            tabs.push(span(" ", s.base));
        }
        put(buf, area, 1, &Line::from(tabs));
        if let Some(today) = &self.snap.today {
            put(buf, area, 2, &budget_line(today, w, s));
        }
    }

    /// The work in hand: the latest Task under way, what it is for, and how many more there are.
    fn in_hand(&self, s: Sty, max: usize) -> Option<Line<'static>> {
        let mut active = self
            .snap
            .tasks
            .iter()
            .rev()
            .filter(|t| t.status == TaskStatus::Active && !self.snap.talks.contains(&t.id));
        let task = active.next()?;
        let more = match active.count() {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        let title = fit(&task.title, max.saturating_sub(width(&more)));
        let goal = self
            .bundle
            .read(&task.serves)
            .filter(|c| !c.is_vision())
            .map(|c| format!("  for {}", why::title(c)))
            .filter(|goal| width(&title) + width(&more) + width(goal) <= max);
        let mut spans = vec![span(title, s.base), span(more, s.dim)];
        spans.extend(goal.map(|g| span(g, s.dim)));
        Some(Line::from(spans))
    }

    /// A view with nothing in it yet: what will be here, and what to say to Theseus to get it.
    fn empty(&self, buf: &mut Buffer, area: Rect, view: View, s: Sty) {
        let (what, say, example) = match view {
            View::Thread => (
                "No goals yet. They say what the work is for.",
                "Tell Theseus what you want, such as",
                "Make this easier to use",
            ),
            View::Deck => (
                "No work yet. What you start can be followed here.",
                "Tell Theseus what you want done, such as",
                "Fix the failing tests",
            ),
            View::Log | View::Chat => (
                "Nothing happened yet. What Theseus does, and why, is written here.",
                "Give it something to do, such as",
                "Fix the failing tests",
            ),
            View::World => (
                "Nothing is written down about this project yet.",
                "Tell Theseus",
                "Read this project and write down what matters",
            ),
        };
        let what = match &self.git.error {
            Some(e) if view == View::Log => {
                format!("What changed in the World cannot be read: {e}")
            }
            None if view == View::Log && self.git.first() => {
                "Reading what changed in the World…".into()
            }
            _ => what.to_owned(),
        };
        let area = Rect {
            y: area.y,
            height: area.height,
            ..chat::column(buf.area)
        };
        let w = usize::from(area.width);
        let mut lines: Vec<Line> = wrap(&what, w)
            .into_iter()
            .map(|l| Line::from(span(l, s.base)))
            .collect();
        let next = wrap(&format!("{say} “{example}”."), w);
        if lines.len() + next.len() < usize::from(area.height) {
            lines.push(Line::default());
        }
        lines.extend(next.into_iter().map(|l| Line::from(span(l, s.dim))));
        for (i, line) in lines.iter().enumerate() {
            put(buf, area, i as u16, line);
        }
    }

    // ── World ───────────────────────────────────────────────────────────────────

    fn world_view(&self, buf: &mut Buffer, area: Rect, s: Sty) {
        let rows = self.world_rows();
        if rows.is_empty() {
            return self.empty(buf, area, View::World, s);
        }
        let titles = rows.iter().map(|r| match r {
            WorldRow::Concept { id } => self.bundle.read(id).map_or(id.as_str(), why::title),
            WorldRow::Group { ty, .. } => why::called_type(ty),
        });
        let need = 4 + titles.map(width).max().unwrap_or(0);
        let lw = pane(need, 36.min(area.width * 2 / 5), area.width * 2 / 5);
        let left = Rect { width: lw, ..area };
        let right = Rect {
            x: area.x + lw + 3,
            width: area.width.saturating_sub(lw + 4),
            ..area
        };
        divider(buf, area, area.x + lw + 1, s);
        let at = self.world_index(&rows);
        let w = usize::from(lw);
        let lines: Vec<Row> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let line = match r {
                    WorldRow::Group { ty, count, open } => Line::from(vec![
                        span(if *open { "▾ " } else { "▸ " }, s.dim),
                        span(fit(why::called_type(ty), w.saturating_sub(8)), s.bold),
                        span(format!(" {count}"), s.dim),
                    ]),
                    WorldRow::Concept { id } => {
                        let c = self.bundle.read(id);
                        let title = c.map_or(id.as_str(), why::title);
                        let glyph = c.map_or("·", status_glyph);
                        Line::from(vec![
                            span(format!("  {glyph} "), s.base),
                            span(fit_title(title, w.saturating_sub(4)), s.base),
                        ])
                    }
                };
                (line, i == at)
            })
            .collect();
        // In the relations, the concept they belong to stays chosen.
        let mark = if self.world.rel.is_some() {
            s.chosen
        } else {
            self.at(s)
        };
        list(buf, left, &lines, mark, s);
        match rows.get(at).map(world_key) {
            Some(WorldKey::Concept(id)) => self.concept_detail(buf, right, &id, s),
            Some(WorldKey::Group(ty)) => {
                let mut out: Vec<Row> = vec![
                    (
                        Line::from(span(why::called_type(&ty).to_owned(), s.bold)),
                        false,
                    ),
                    (Line::default(), false),
                ];
                for c in self
                    .bundle
                    .concepts()
                    .filter(|c| c.ty.as_deref().unwrap_or(model::UNTYPED) == ty)
                {
                    out.push((
                        Line::from(vec![
                            span(format!("{} ", status_glyph(c)), s.base),
                            span(why::title(c).to_owned(), s.base),
                        ]),
                        false,
                    ));
                    if let Some(d) = &c.description {
                        out.push((
                            Line::from(span(
                                format!("  {}", fit(d, usize::from(right.width) - 2)),
                                s.dim,
                            )),
                            false,
                        ));
                    }
                }
                list(buf, right, &out, s.sel, s);
            }
            None => {}
        }
    }

    /// Title, one dim line of what it is, its path, its description, how far a goal is, then its
    /// relations, its thread up to the Vision and its text: the same order for every concept.
    fn concept_detail(&self, buf: &mut Buffer, area: Rect, id: &str, s: Sty) {
        let Some(c) = self.bundle.read(id) else {
            return;
        };
        let w = usize::from(area.width);
        let mut out: Vec<Row> = vec![(Line::from(span(why::title(c).to_owned(), s.bold)), false)];
        let verified = verified(c);
        out.push((
            Line::from(span(
                format!("{} · {} · {verified}", why::kind(c), concept_status(c)),
                s.dim,
            )),
            false,
        ));
        out.push((Line::from(span(c.id.to_string(), s.dim)), false));
        if let Some(d) = &c.description {
            out.push((Line::default(), false));
            out.extend(plain(md::lines(d, s.base, w, s)));
        }
        let standing = sheet::standing(c, w, s);
        if !standing.is_empty() {
            out.push((Line::default(), false));
            out.extend(plain(standing));
        }
        let rels = self.relations(id);
        if !rels.is_empty() {
            out.push((Line::default(), false));
            out.push((
                Line::from(span(format!("Relations {}", rels.len()), s.dim)),
                false,
            ));
        }
        for (i, (rel, other, outgoing)) in rels.iter().enumerate() {
            let target = self.bundle.read(other);
            let arrow = if *outgoing { "→" } else { "←" };
            let mut spans = vec![span(format!("  {arrow} {rel:<13} "), s.dim)];
            match target {
                Some(t) => {
                    spans.push(span(format!("{} ", why::kind(t)), s.dim));
                    spans.push(span(why::title(t).to_owned(), s.base));
                }
                None => spans.push(span(format!("✗ {other} (missing)"), s.red)),
            }
            out.push((Line::from(spans), self.world.rel == Some(i)));
        }
        // only a goal has to lead to the Vision; for anything else no way up is no alarm
        let reaches = |w: theseus_canon::Why| w.end == theseus_canon::ThreadEnd::Vision;
        if !c.is_vision() && (c.is_type("Goal") || self.bundle.why(id).is_some_and(reaches)) {
            out.push((Line::default(), false));
            out.push((Line::from(span("What it is for", s.dim)), false));
            out.extend(plain(why_rows(&why::concept(&self.bundle, id), "  ", w, s)));
        }
        let text = sheet::concept_text(c, w, s);
        if !text.is_empty() {
            out.push((Line::default(), false));
            out.push((Line::from(span("Text · PgDn reads it", s.dim)), false));
            out.extend(plain(text));
        }
        list(buf, area, &out, self.at(s), s);
    }

    // ── Thread ──────────────────────────────────────────────────────────────────

    fn thread_view(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let rows = model::thread_rows(&self.bundle, &self.snap);
        if rows.is_empty() {
            return self.empty(buf, area, View::Thread, s);
        }
        let need = rows.iter().map(|r| self.thread_need(r)).max().unwrap_or(0);
        let lw = pane(need, 44.min(area.width / 2), area.width / 2);
        let left = Rect { width: lw, ..area };
        let right = Rect {
            x: area.x + lw + 3,
            width: area.width.saturating_sub(lw + 4),
            ..area
        };
        divider(buf, area, area.x + lw + 1, s);
        let at = rows
            .iter()
            .position(|r| Some(&r.node) == self.thread.as_ref())
            .unwrap_or(0);
        let w = usize::from(lw);
        // the rows that can be in sight with the one under the cursor
        let h = usize::from(area.height);
        let lines: Vec<Row> = rows
            .iter()
            .enumerate()
            .skip(at.saturating_sub(h))
            .take(2 * h)
            .map(|(i, r)| {
                let mut spans = vec![span(r.prefix.clone(), s.dim)];
                let room = w.saturating_sub(width(&r.prefix));
                match &r.node {
                    Node::Goal(id) => {
                        let c = self.bundle.read(id);
                        let kind = c.map_or_else(|| "Goal".into(), why::kind);
                        let far = c.is_some_and(|c| c.horizon.as_deref() == Some("epoch"));
                        let lead = match kind.as_str() {
                            "Vision" => "◆ Vision ",
                            _ if far => "◇ ",
                            _ => "○ ",
                        };
                        let room = room.saturating_sub(width(lead));
                        spans.push(span(lead, s.dim));
                        spans.push(span(
                            fit(
                                &c.map_or_else(|| id.clone(), |c| why::called(&self.bundle, c)),
                                room,
                            ),
                            s.bold,
                        ));
                    }
                    Node::Task(id) => match self.snap.task(*id) {
                        Some(t) => {
                            let gs = if t.status == TaskStatus::Failed && !t.was_stopped() {
                                s.red
                            } else {
                                s.base
                            };
                            spans.push(span(format!("{} ", task_glyph(t)), gs));
                            let via = r.via.as_deref().map(via);
                            let room = room.saturating_sub(2 + via.as_deref().map_or(0, width));
                            spans.push(span(fit(self.work_title(t), room), s.base));
                            spans.extend(via.map(|v| span(v, s.dim)));
                        }
                        None => spans.push(span(id.to_string(), s.dim)),
                    },
                    Node::Broken => spans.push(span("✗ Not under any goal", s.red)),
                }
                (Line::from(spans), i == at)
            })
            .collect();
        list(buf, left, &lines, self.at(s), s);
        let rw = usize::from(right.width);
        let out: Vec<Line> = match &rows[at].node {
            Node::Goal(id) => self.goal_detail(id, &rows, at, rw, s),
            Node::Task(id) => self.task_detail(*id, rw, s),
            Node::Broken => vec![
                Line::from(span("Not under any goal", s.red)),
                Line::default(),
                Line::from(span(
                    "Nothing says what the work and goals below are for.",
                    s.base,
                )),
                Line::from(span("Pick one to see where its thread stops.", s.dim)),
            ],
        };
        reading(buf, right, out, s);
    }

    /// A Task by its title, unless that only says its goal's over again, right under it.
    fn work_title<'a>(&self, t: &'a Task) -> &'a str {
        match self.bundle.read(&t.serves) {
            Some(goal) if t.parent.is_none_or(|p| self.snap.talks.contains(&p)) => {
                match goal.title.as_deref() == Some(t.title.as_str()) {
                    true => "The work on it",
                    false => &t.title,
                }
            }
            _ => &t.title,
        }
    }

    /// How wide a row of the Goals is when nothing in it is cut.
    fn thread_need(&self, r: &ThreadRow) -> usize {
        let text = match &r.node {
            Node::Goal(id) => self.bundle.read(id).map_or(width(id), |c| {
                let lead = if c.is_vision() { "Vision " } else { "" };
                width(lead) + width(&why::called(&self.bundle, c))
            }),
            Node::Task(id) => {
                let title = (self.snap.task(*id)).map_or(0, |t| width(self.work_title(t)));
                title + r.via.as_deref().map_or(0, |v| width(&via(v)))
            }
            Node::Broken => 0,
        };
        width(&r.prefix) + 2 + text
    }

    /// A goal as the World shows a concept, then every Task under it, its children's included.
    fn goal_detail(
        &self,
        id: &str,
        rows: &[ThreadRow],
        at: usize,
        w: usize,
        s: Sty,
    ) -> Vec<Line<'static>> {
        let Some(c) = self.bundle.read(id) else {
            return Vec::new();
        };
        let mut out = vec![
            Line::from(span(why::called(&self.bundle, c), s.bold)),
            Line::from(span(
                format!("{} · {}", why::kind(c), concept_status(c)),
                s.dim,
            )),
            Line::from(span(c.id.to_string(), s.dim)),
        ];
        if let Some(d) = &c.description {
            out.push(Line::default());
            out.extend(md::lines(d, s.base, w, s));
        }
        let standing = sheet::standing(c, w, s);
        if !standing.is_empty() {
            out.push(Line::default());
            out.extend(standing);
        }
        out.push(Line::default());
        let depth = |r: &ThreadRow| width(&r.prefix);
        let under: Vec<&Task> = rows[at + 1..]
            .iter()
            .take_while(|r| depth(r) > depth(&rows[at]))
            .filter_map(|r| match r.node {
                Node::Task(t) => self.snap.task(t),
                _ => None,
            })
            .collect();
        if under.is_empty() {
            out.push(Line::from(span("No work under this goal yet", s.dim)));
        } else {
            out.push(Line::from(span(format!("Work {}", under.len()), s.dim)));
        }
        for t in under {
            out.push(Line::from(vec![
                span(format!("  {} ", task_glyph(t)), s.base),
                span(t.title.clone(), s.base),
                span(format!(" · {}", t.id), s.dim),
            ]));
        }
        if !c.is_vision() {
            out.push(Line::default());
            out.push(Line::from(span("What it is for", s.dim)));
            out.extend(why_rows(&why::concept(&self.bundle, id), "  ", w, s));
        }
        let text = sheet::concept_text(c, w, s);
        if !text.is_empty() {
            out.push(Line::default());
            out.push(Line::from(span("Text · PgDn reads it", s.dim)));
            out.extend(text);
        }
        out
    }

    fn task_detail(&self, id: theseus_ledger::TaskId, w: usize, s: Sty) -> Vec<Line<'static>> {
        let Some(t) = self.snap.task(id) else {
            return Vec::new();
        };
        let serves = self
            .bundle
            .read(&t.serves)
            .map_or(t.serves.as_str(), why::title);
        let serves = match serves == t.title {
            true => "its goal",
            false => serves,
        };
        let mut out = vec![
            Line::from(span(t.title.clone(), s.bold)),
            Line::from(span(format!("{} · serves {serves}", t.stands()), s.dim)),
            Line::from(span(id.to_string(), s.dim)),
            Line::default(),
        ];
        out.extend(why_rows(
            &why::chain(self.reader.conn(), &self.bundle, &Cite::Task(id)),
            "",
            w,
            s,
        ));
        out.push(Line::default());
        out.extend(self.ran_for(id, w, s));
        out
    }

    // ── Deck ────────────────────────────────────────────────────────────────────

    /// What needs you first, each petition a card: the whole question, then the keys that
    /// answer it. Then the work.
    fn deck_view(&self, buf: &mut Buffer, area: Rect, s: Sty) {
        let keys = self.deck_rows();
        if keys.is_empty() && self.answered.is_empty() && self.proposals.decided.is_empty() {
            return self.empty(buf, area, View::Deck, s);
        }
        let sel = self
            .deck
            .filter(|k| keys.contains(k))
            .or_else(|| keys.first().copied());
        if self.proposal_page(buf, area, sel, s) {
            return;
        }
        // a change to the World is read in the right pane, so it gets the room
        let lw = match sel {
            Some(DeckKey::Proposal(_)) if self.proposals.page.get() => area.width,
            Some(DeckKey::Proposal(_)) => (area.width * 2 / 5).min(60),
            _ => (area.width * 3 / 5).max(40),
        }
        .min(area.width.saturating_sub(2)); // the column of the box ends there
        let left = Rect { width: lw, ..area };
        let right = Rect {
            x: area.x + lw + 3,
            width: area.width.saturating_sub(lw + 4),
            ..area
        };
        if right.width > 0 {
            divider(buf, area, area.x + lw + 1, s);
        }
        let w = usize::from(lw);
        let mut rows: Vec<Row> = Vec::new();
        let open: Vec<_> = self.snap.open_petitions().collect();
        let receipts: Vec<_> = self
            .answered
            .iter()
            .filter_map(|id| self.snap.petition(*id).filter(|p| p.answer.is_some()))
            .collect();
        let needs = self.needs_you();
        if needs > 0 {
            rows.push((
                Line::from(vec![
                    span("Needs you ", s.bold),
                    span(needs.to_string(), s.dim),
                ]),
                false,
            ));
        }
        let mut below = 0;
        for p in &open {
            let here = sel == Some(DeckKey::Petition(p.id));
            let choices = if here {
                self.deck_choice_rows(self.deck_choices(p.id), w, s)
            } else {
                Vec::new()
            };
            below = below.max(choices.len());
            let gutter = self
                .mark(Fresh::Petition(p.id))
                .map_or_else(|| " ".to_owned(), String::from);
            let mut question = md::lines(&p.question, s.base, w.saturating_sub(3), s);
            // on a small screen the choices stay in sight, and the end of a long question gives way
            let room = usize::from(area.height)
                .saturating_sub(choices.len())
                .max(1);
            if here && question.len() > room {
                question.truncate(room);
                if let Some(last) = question.last_mut() {
                    let said = fit(&last.to_string(), w.saturating_sub(18));
                    *last = span(format!("{said} … F1 shows all"), s.base).into();
                }
            }
            for (k, text) in question.into_iter().enumerate() {
                let mut line = if k == 0 {
                    vec![span(gutter.clone(), s.base), span("⚑ ", s.red)]
                } else {
                    vec![span("   ", s.base)]
                };
                line.extend(text.spans);
                rows.push((Line::from(line), here));
            }
            rows.extend(choices.into_iter().map(|line| (line, false)));
        }
        below = below.max(self.proposal_cards(&mut rows, sel, w, s));
        for p in &receipts {
            let text = format!(
                "answered “{}” · {}",
                p.answer.as_deref().unwrap_or(""),
                p.question
            );
            rows.push((
                Line::from(vec![
                    span(" ✓ ", s.dim),
                    span(fit(&text, w.saturating_sub(3)), s.dim),
                ]),
                false,
            ));
        }
        let decided = self.proposal_receipts(w, s);
        let past = receipts.len() + decided.len();
        rows.extend(decided);
        if needs > 0 || past > 0 || !self.snap.proposals.is_empty() {
            rows.push((Line::default(), false));
        }
        self.work_rows(&mut rows, sel, w, s);
        list_with(buf, left, &rows, below, self.at(s), s);
        let rw = usize::from(right.width);
        let out = match sel {
            Some(DeckKey::Petition(p)) => self.petition_pane(p, rw, s),
            Some(DeckKey::Proposal(p)) => return self.proposal_pane(buf, right, p, s),
            Some(row) => self.work_pane(row, rw, s),
            None => Vec::new(),
        };
        reading(buf, right, out, s);
    }

    /// Who asked and for what; the why chain folded behind Enter.
    fn petition_pane(&self, id: PetitionId, w: usize, s: Sty) -> Vec<Line<'static>> {
        let Some(p) = self.snap.petition(id) else {
            return Vec::new();
        };
        let asker = self
            .snap
            .execs
            .iter()
            .find(|e| e.id == p.execution)
            .map_or_else(|| "crew".to_owned(), |e| e.role.clone());
        let mut out: Vec<Line<'static>> = wrap(&format!("The {asker} asks"), w)
            .into_iter()
            .map(|l| Line::from(span(l, s.dim)))
            .collect();
        if let Some(t) = self.snap.work_of(id) {
            out.extend(
                wrap(&format!("for {}", t.title), w)
                    .into_iter()
                    .map(|l| Line::from(span(l, s.base))),
            );
        }
        out.extend(
            wrap("It waits until you answer", w)
                .into_iter()
                .map(|l| Line::from(span(l, s.dim))),
        );
        out.push(Line::default());
        out.push(Line::from(span("why · how it came to this", s.dim)));
        out
    }

    // ── Log ─────────────────────────────────────────────────────────────────────

    fn log_view(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let lw = 24.min(area.width * 3 / 10);
        let left = Rect { width: lw, ..area };
        let right = Rect {
            x: area.x + lw + 3,
            width: area.width.saturating_sub(lw + 4),
            ..area
        };
        let watches = self.watches();
        let Some(wi) = self.watch_index(&watches) else {
            return self.empty(buf, area, View::Log, s);
        };
        divider(buf, area, area.x + lw + 1, s);
        let watch_name = |g: &model::WatchGroup| {
            if g.watch == Watch::Night {
                ("☾", "night")
            } else {
                ("☀", "day")
            }
        };
        let wrows: Vec<Row> = watches
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let (sym, name) = watch_name(g);
                let label = format!(" {sym} {} {name}", g.label());
                let n = g.items.len().to_string();
                let pad = usize::from(lw).saturating_sub(width(&label) + width(&n) + 1);
                (
                    Line::from(vec![
                        span(label, s.base),
                        span(" ".repeat(pad), s.base),
                        span(n, s.dim),
                    ]),
                    i == wi,
                )
            })
            .collect();
        // the watch on show is chosen; the cursor is the entry and its citation
        list(buf, left, &wrows, s.chosen, s);

        let group = &watches[wi];
        let sel = self.item_at(group);
        let fixes = model::corrections(&self.snap.log);
        let w = usize::from(right.width);
        let night = group.watch == Watch::Night;
        let (sym, name) = watch_name(group);
        let mut title = format!("{sym} {name} watch · {}", group.label());
        if let Some(from) = when::begins(&group.day) {
            title.push_str(&format!(" · UTC day, from {from}"));
        }
        if let Some(e) = &self.git.error {
            title.push_str(&format!(" · changes of the World cannot be read: {e}"));
        } else if wi == 0 && self.git.more {
            title.push_str(" · older changes of the World are not shown");
        }
        let title = Line::from(span(title, s.dim));
        let mut rows: Vec<(Line<'static>, Option<Item>)> = vec![(ellipsize(&title, w), None)];
        let cursor = self.cursor(s);
        // the row of the citation under the cursor
        let mut picked = None;
        // a watch keeps its UTC day: where the operator's date is another, it is said
        let mut date = group.day.clone();
        for &item in &group.items {
            let selected = sel == Some(item);
            let on = when::day(match item {
                Item::Entry(i) => &self.snap.log[i].at,
                Item::Change(k) => &self.git.changes[k].at,
            });
            if on != date {
                rows.push((
                    Line::from(span(format!(" {}", when::label(&on)), s.dim)),
                    None,
                ));
                date = on;
            }
            let i = match item {
                Item::Entry(i) => i,
                Item::Change(k) => {
                    let at = selected.then_some(cursor);
                    let change = sheet::change_rows(&self.bundle, &self.git.changes[k], at, w, s);
                    rows.extend(change.into_iter().map(|l| (l, Some(item))));
                    continue;
                }
            };
            let e = &self.snap.log[i];
            let captain = e.signer == Signer::Captain;
            let plain = record::plainly(e, &self.snap);
            let gutter = if captain {
                span("▌", s.bold)
            } else {
                match self.mark(Fresh::Entry(e.id)) {
                    Some(m) => span(m.to_string(), s.base),
                    None => span(" ", s.base),
                }
            };
            let bar = if captain {
                span("▌", s.bold)
            } else {
                span(" ", s.base)
            };
            // in a day watch a dream is rare enough to mark; in a night watch it is the rule
            let moon = if e.dream && !night { "☾" } else { " " };
            let time = format!("{}{moon}", e.time());
            let time_style = if selected { s.bold } else { s.dim };
            let struck = fixes.get(&e.id);
            let mut text_style = if e.dream {
                s.base.add_modifier(Modifier::ITALIC)
            } else {
                s.base
            };
            if struck.is_some() {
                text_style = s.dim.add_modifier(Modifier::CROSSED_OUT);
            }
            if captain {
                text_style = s.bold;
            }
            let mut lead: Vec<Span<'static>> = Vec::new();
            if let Some(of) = e.corrects {
                let when = self
                    .snap
                    .log
                    .iter()
                    .find(|o| o.id == of)
                    .map_or_else(|| of.to_string(), reader::Entry::time);
                lead.push(span("correction ", s.red.add_modifier(Modifier::BOLD)));
                lead.push(span(format!("↑{when} — "), s.dim));
            }
            let lead_w: usize = lead.iter().map(|sp| width(&sp.content)).sum();
            let room = w.saturating_sub(8);
            // spaces that are not Markdown's keep the room of what leads the first row
            let text = format!(
                "{}{}",
                "\u{a0}".repeat(lead_w),
                plain.as_ref().map_or(&e.text, |p| &p.text)
            );
            let mut text_lines = md::lines(&text, text_style, room, s);
            // the forward link to the correction goes on the last line, or on a line of its own
            let link = struck.map(|by| {
                let ids: Vec<String> = by.iter().map(ToString::to_string).collect();
                format!("  → correction {}", ids.join(", "))
            });
            if let (Some(link), Some(last)) = (&link, text_lines.last())
                && last.width() + width(link) > room
            {
                text_lines.push(Line::default());
            }
            if let Some(first) = text_lines.first_mut().and_then(|l| l.spans.first_mut()) {
                first.content = first
                    .content
                    .chars()
                    .skip(lead_w)
                    .collect::<String>()
                    .into();
            }
            let n = text_lines.len();
            for (k, t) in text_lines.into_iter().enumerate() {
                let mut spans = if k == 0 {
                    vec![gutter.clone(), span(time.clone(), time_style)]
                } else {
                    vec![bar.clone(), span("      ", s.base)]
                };
                spans.push(span(" ", s.base));
                if k == 0 {
                    spans.extend(lead.iter().cloned());
                }
                spans.extend(t.spans);
                if k + 1 == n
                    && let Some(link) = &link
                {
                    spans.push(span(link.clone(), s.red));
                }
                rows.push((Line::from(spans), Some(item)));
            }
            // citations, then who signed it, beside them
            let mut cites = vec![bar.clone(), span("       ", s.base)];
            let mut used = 8;
            for (k, c) in e.cites.iter().enumerate() {
                let open = self.log.open == Some((e.id, k));
                let mut style = if open {
                    s.base.add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
                } else {
                    s.dim
                };
                let text = if open {
                    format!("[{c} ▾]")
                } else {
                    format!("[{c}]")
                };
                if used > 8 && used + width(&text) > w {
                    let next = vec![bar.clone(), span("       ", s.base)];
                    let full = std::mem::replace(&mut cites, next);
                    rows.push((Line::from(full), Some(item)));
                    used = 8;
                }
                used += width(&text) + 1;
                if selected && k == self.log.cite.min(e.cites.len() - 1) {
                    style = style.patch(cursor);
                    picked = Some(rows.len());
                }
                cites.push(span(text, style));
                cites.push(span(" ", s.base));
            }
            let sig = match plain {
                Some(p) if p.yours => "— you".to_owned(),
                Some(_) => "— Theseus".to_owned(),
                None => signature(&e.signer),
            };
            let sig_style = if captain { s.bold } else { s.dim };
            if used + width(&sig) < w {
                cites.push(span(" ", s.base));
                cites.push(span(sig, sig_style));
                rows.push((Line::from(cites), Some(item)));
            } else {
                rows.push((Line::from(cites), Some(item)));
                rows.push((
                    Line::from(vec![
                        bar.clone(),
                        span("       ", s.base),
                        span(sig, sig_style),
                    ]),
                    Some(item),
                ));
            }
            if self.log.open.is_some_and(|(id, _)| id == e.id) {
                for l in why_rows(&self.log.why, "       ┆ ", w, s) {
                    rows.push((l, Some(item)));
                }
            }
        }
        // keep the selected entry, and its unfolded chain, on screen
        let h = usize::from(right.height);
        let first = rows
            .iter()
            .position(|(_, e)| *e == sel && sel.is_some())
            .unwrap_or(0);
        let last = rows
            .iter()
            .rposition(|(_, e)| *e == sel && sel.is_some())
            .unwrap_or(0);
        let mut top = self.log.scroll.min(rows.len().saturating_sub(1));
        if last - first >= h {
            // longer than the window: ↑ and ↓ go through it, and a key for a citation shows it
            let row = picked.filter(|_| self.log.reveal);
            top = row.unwrap_or(top).clamp(first, last + 1 - h);
        } else if first < top {
            top = first;
        } else if last >= top + h {
            top = last + 1 - h;
        }
        self.log.reveal = false;
        self.log.scroll = top;
        self.log.over = (
            top.saturating_sub(first),
            (last + 1).saturating_sub(top + h),
        );
        for (k, (line, _)) in rows.iter().skip(top).take(h).enumerate() {
            buf.set_line(right.x, right.y + k as u16, line, right.width);
        }
        // what arrived is seen once it is on screen; what landed below says so, on a row of its own
        let news = |rows: &[(Line, Option<Item>)]| -> BTreeSet<EntryId> {
            let entry = |r: &(Line, Option<Item>)| match r.1 {
                Some(Item::Entry(i)) => Some(self.snap.log[i].id),
                _ => None,
            };
            let ids = rows.iter().filter_map(entry);
            ids.filter(|id| self.log.unseen.contains(id)).collect()
        };
        let end = (top + h).min(rows.len());
        let mut seen = news(&rows[top..end]);
        let mut below = news(&rows[end..]).difference(&seen).count();
        if below > 0 && h > 1 {
            seen = news(&rows[top..end - 1]);
            below = news(&rows[end - 1..]).difference(&seen).count();
        }
        self.log.unseen.retain(|id| !seen.contains(id));
        if below > 0 && h > 1 {
            let tag = Line::from(vec![
                span("↓ ", s.dim),
                span(format!("{below} new"), s.bold),
                span(" · ", s.dim),
                span("End", s.bold),
                span(" latest", s.dim),
            ]);
            let tw = tag.width() as u16;
            let y = right.y + right.height - 1;
            buf.set_string(right.x, y, " ".repeat(w), s.base);
            buf.set_line(right.x + right.width.saturating_sub(tw), y, &tag, tw);
        }
    }

    // ── Console and footer ──────────────────────────────────────────────────────

    /// The keys that do something right now, where the cursor is.
    pub(crate) fn keys(&self) -> Vec<(String, String)> {
        if self.connect.is_open() {
            return self.models_keys();
        }
        let esc = match self.console.prompt {
            Prompt::Say => "clear",
            _ => "set aside",
        };
        match self.commands().len() {
            0 => {}
            1 => return pairs(&[("Enter", "run"), ("Esc", esc)]),
            _ => return pairs(&[("↑↓", "choose"), ("Enter", "run"), ("Esc", esc)]),
        }
        if self.typing() {
            return pairs(match self.console.prompt {
                p if p.talks() && self.console.line.text.starts_with('/') => {
                    return pairs(&[("Enter", "run"), ("Esc", esc)]);
                }
                Prompt::Change(_) => &[("Enter", "put it on the card"), ("Esc", "set aside")],
                Prompt::Say if self.awaits_agreement() => {
                    &[("Enter", "send · it decides nothing"), ("Esc", "clear")]
                }
                Prompt::Say => &[
                    ("Enter", "send"),
                    ("Alt+Enter", "new line"),
                    ("Esc", "clear"),
                ],
                Prompt::Discuss(_) | Prompt::DiscussChange(_) => {
                    &[("Enter", "send · it stays open"), ("Esc", "set aside")]
                }
                Prompt::Reject(_) => &[
                    ("Enter", "read it once more, then send"),
                    ("PgUp PgDn", "read"),
                    ("Esc", "set aside"),
                ],
                Prompt::Answer(_) => &[
                    ("Enter", "read it once more, then send"),
                    ("Esc", "set aside"),
                ],
                Prompt::Correct(_) => &[
                    ("Enter", "append a correction · the entry stays as written"),
                    ("Esc", "set aside"),
                ],
            });
        }
        if let Some(keys) = self.sheet_keys() {
            return keys;
        }
        match self.view {
            View::Chat if self.on_fonts() => {
                pairs(&[("Enter", "do it"), ("←→", "choose"), ("Esc", "leave it")])
            }
            View::Chat if self.at_home() => {
                let enter = match self.blocked() {
                    Some(_) if self.example.is_none() => self.connects(),
                    _ => "send",
                };
                pairs(&[("Enter", enter), ("↑↓", "examples"), ("/", "commands")])
            }
            View::Chat if !self.goal_choices().is_empty() => pairs(&[
                ("←→", "choose"),
                ("Enter", if self.chat.hidden { "show it" } else { "pick" }),
                ("Esc", "back"),
                ("/", "commands"),
            ]),
            View::Chat => {
                let mut out = match self.chat.pick {
                    Some(_) if self.chat.hidden => {
                        pairs(&[("Enter", "show it"), ("Esc", "leave it")])
                    }
                    Some(Choice::Reply(..) | Choice::Send | Choice::Verdict(..)) => pairs(&[
                        ("←→", "choose"),
                        ("Enter", "answer · it is final"),
                        ("Esc", "leave it"),
                    ]),
                    Some(c) if c.reads() || c == Choice::AllHelp => {
                        pairs(&[("←→", "choose"), ("Enter", "read it"), ("Esc", "leave it")])
                    }
                    Some(_) => pairs(&[("←→", "choose"), ("Enter", "do it"), ("Esc", "leave it")]),
                    None if self.hushed => Vec::new(),
                    None if self.speaking.is_some() => pairs(&[("Esc", "stop")]),
                    None if self.blocked().is_some() => pairs(&[("Enter", self.connects())]),
                    None => pairs(&[("Enter", "send")]),
                };
                if self.choices().len() < 2 && self.chat.pick.is_some() {
                    out.retain(|(key, _)| key != "←→");
                }
                // the most useful first: a narrow footer drops the last
                if self.chat.pick.is_none() && !self.choices().is_empty() {
                    out.extend(pairs(&[("←→", "choose")]));
                }
                if self.snap.open_petitions().next().is_some() {
                    out.extend(pairs(&[(View::Deck.key(), "answer ⚑")]));
                }
                if self.chat.pick.is_none() {
                    out.extend(pairs(&[("/", "commands")]));
                }
                if self.chat.rows > self.chat.height {
                    let keys = match self.chat.pick {
                        Some(_) => "PgUp PgDn",
                        None => "↑↓",
                    };
                    out.extend(pairs(&[(keys, "scroll")]));
                }
                out
            }
            View::World => {
                let rows = self.world_rows();
                if rows.is_empty() {
                    return pairs(&[("Esc", "back")]);
                }
                let mut out = if self.world.rel.is_some() {
                    let mut out = pairs(&[
                        ("↑↓", "relation"),
                        ("Enter", "go there"),
                        ("PgDn", "read"),
                        ("←", "list"),
                    ]);
                    let related = self.selected_concept().map(|id| self.relations(&id).len());
                    if related < Some(2) {
                        out.remove(0);
                    }
                    out
                } else {
                    let mut out = Vec::new();
                    if rows.len() > 1 {
                        out.extend(pairs(&[("↑↓", "move")]));
                    }
                    match rows.get(self.world_index(&rows)) {
                        Some(WorldRow::Group { open, .. }) => {
                            out.extend(pairs(&[("Enter", if *open { "fold" } else { "unfold" })]))
                        }
                        Some(WorldRow::Concept { id }) if !self.relations(id).is_empty() => {
                            out.extend(pairs(&[("Enter", "relations")]))
                        }
                        _ => {}
                    }
                    if self.selected_concept().is_some() {
                        out.extend(pairs(&[("PgDn", "read")]));
                    }
                    out
                };
                if !self.world.back.is_empty() {
                    out.extend(pairs(&[("Backspace", "back")]));
                }
                out
            }
            View::Thread => {
                let mut out = pairs(&[("↑↓", "move")]);
                let rows = model::thread_rows(&self.bundle, &self.snap);
                let at = rows.iter().find(|r| Some(&r.node) == self.thread.as_ref());
                match at.or(rows.first()).map(|r| &r.node) {
                    Some(Node::Goal(_)) => out.extend(pairs(&[("PgDn", "read")])),
                    Some(Node::Task(_)) => out.extend(pairs(&[("PgDn", "read why")])),
                    _ => {}
                }
                out
            }
            View::Deck => {
                let keys = self.deck_rows();
                let sel = self
                    .deck
                    .filter(|k| keys.contains(k))
                    .or_else(|| keys.first().copied());
                match sel {
                    Some(DeckKey::Petition(_)) => {
                        let enter = match self.answer {
                            None => {
                                let keys = [("←→", "choose"), ("Enter", "why"), ("↑↓", "move")];
                                return pairs(&keys);
                            }
                            Some(Choice::Why(_)) => "why",
                            Some(Choice::Reply(..)) => "answer · it is final",
                            _ => "write",
                        };
                        pairs(&[("Enter", enter), ("←→", "choose"), ("Esc", "leave it")])
                    }
                    Some(DeckKey::Proposal(p)) => self.proposal_keys(p),
                    Some(row) => {
                        let mut out = pairs(&[("↑↓", "move")]);
                        if self.can_stop(row) {
                            out.extend(pairs(&[("→", "stop it")]));
                        }
                        out.extend(pairs(&[("Enter", "read why")]));
                        out
                    }
                    None => Vec::new(),
                }
            }
            View::Log => {
                let watches = self.watches();
                let Some(w) = self.watch_index(&watches) else {
                    return Vec::new();
                };
                let g = &watches[w];
                let Some(item) = self.item_at(g) else {
                    return Vec::new();
                };
                let mut out = Vec::new();
                if g.items.len() > 1 || self.log.over != (0, 0) {
                    out.extend(pairs(&[("↑↓", "entry")]));
                }
                match item {
                    Item::Entry(i) => {
                        let e = &self.snap.log[i];
                        if e.cites.len() > 1 {
                            out.extend(pairs(&[("←→", "citation")]));
                        }
                        let open = self.log.open.is_some_and(|(id, _)| id == e.id);
                        out.extend(pairs(&[
                            ("Enter", if open { "fold" } else { "why" }),
                            ("Ctrl+E", "correct"),
                        ]));
                    }
                    Item::Change(_) => out.extend(pairs(&[("Enter", "what changed")])),
                }
                if watches.len() > 1 {
                    out.extend(pairs(&[("PgUp PgDn", "watch")]));
                }
                if g.items.last() != Some(&item) {
                    out.extend(pairs(&[("End", "latest")]));
                }
                out
            }
        }
    }

    /// The last rows of `area`, under the box: a notice, whole, or the keys that do something
    /// now. Keys go whole or not at all, and the way to the other views goes last. Returns how
    /// many rows it took.
    fn footer(&self, buf: &mut Buffer, area: Rect, s: Sty) {
        let col = chat::column(area);
        let w = usize::from(col.width);
        let last = area.y + area.height - 1;
        let row = |y| Rect {
            y,
            height: 1,
            ..col
        };
        if let Some((_, red)) = &self.notice {
            let style = if *red { s.red } else { s.base };
            let lines = self.notice_lines(area);
            let top = last + 1 - lines.len() as u16;
            for (i, line) in lines.into_iter().enumerate() {
                put(buf, row(top + i as u16), 0, &Line::from(span(line, style)));
            }
            return;
        }
        let keys = self.keys();
        let wide = |p: &[(String, String)]| Line::from(keys_line(p, s)).width();
        // while a model is connected, Tab is the list's
        let views = if self.connect.is_open() {
            "F1-F5"
        } else {
            "Tab"
        };
        let ends = [
            pairs(&[(views, "views"), ("Ctrl+C", "quit")]),
            pairs(&[(views, "views")]),
        ];
        let fits = |n: usize, end: &[(String, String)]| {
            let gap = if n > 0 && !end.is_empty() { 2 } else { 0 };
            wide(&keys[..n]) + gap + wide(end) <= w
        };
        let least = keys.len().min(1);
        let end = ends
            .iter()
            .find(|end| fits(keys.len(), end))
            .or_else(|| ends.last().filter(|end| fits(least, end)));
        let end = end.map_or(&[][..], Vec::as_slice);
        let n = (least..=keys.len())
            .rev()
            .find(|n| fits(*n, end))
            .unwrap_or(least);
        put(buf, row(last), 0, &clip(keys_line(&keys[..n], s), w));
        let right = Line::from(keys_line(end, s));
        let rw = right.width() as u16;
        buf.set_line(col.x + col.width.saturating_sub(rw), last, &right, rw);
    }

    /// The rows of the notice, which takes the footer's place.
    fn notice_lines(&self, area: Rect) -> Vec<String> {
        let w = usize::from(chat::column(area).width);
        let text = self.notice.as_ref().map(|(text, _)| text);
        let mut lines = text.map_or_else(Vec::new, |t| wrap(t, w));
        if lines.len() > 3 {
            // what is left out is said to be
            let rest = lines.split_off(3);
            lines[2] = fit(&format!("{} {}", lines[2], rest[0]), w);
            if !lines[2].ends_with('…') {
                lines[2] = format!("{}…", fit(&lines[2], w.saturating_sub(1)));
            }
        }
        lines
    }
}

/// Today's spend has reached a daily cap.
fn over(today: &reader::Today) -> bool {
    let (cap, spent) = (&today.cap, &today.spent);
    cap.tokens.is_some_and(|l| spent.tokens.total() >= l)
        || cap.cost.is_some_and(|l| spent.cost >= l)
}

/// The one phrase for what waits on the operator, agreeing with its count.
/// One capped measure of today's spend: all of it, the dreams' part, the cap, and how to write
/// an amount of it.
struct Gauge {
    used: f64,
    dreamt: f64,
    limit: f64,
    fmt: fn(f64) -> String,
}

/// Today's spend. Against a daily cap, a bar of eighth blocks on a dim `·` track, the dreams'
/// part dim after the waking ink, then `820k / 1M (82%)` right-aligned in a slot fixed by the
/// cap, so the bar never moves, then the dreams' part; red only once the cap is reached. With no
/// cap, the numbers and the words `no daily cap`, and no bar; and nothing while there is neither.
fn budget_line(today: &reader::Today, w: usize, s: Sty) -> Line<'static> {
    let (spent, dream) = (&today.spent, &today.dream);
    let label = span("today  ", s.dim);
    let gauges = [
        today.cap.tokens.map(|l| Gauge {
            used: spent.tokens.total() as f64,
            dreamt: dream.tokens.total() as f64,
            limit: l as f64,
            fmt: |x| why::tokens(x as u64),
        }),
        today.cap.cost.map(|l| Gauge {
            used: spent.cost,
            dreamt: dream.cost,
            limit: l,
            fmt: why::usd,
        }),
    ];
    // the measure nearest its cap is the one that stops runs first
    let Some(Gauge {
        used,
        dreamt,
        limit,
        fmt,
    }) = gauges
        .into_iter()
        .flatten()
        .max_by(|a, b| (a.used / a.limit).total_cmp(&(b.used / b.limit)))
    else {
        if spent.requests == 0 && dream.requests == 0 {
            return Line::default();
        }
        let mut spans = vec![label];
        if spent.requests == 0 {
            spans.push(span("nothing spent", s.dim));
        } else {
            spans.push(span(
                format!("{} tokens", why::tokens(spent.tokens.total())),
                s.base,
            ));
            if spent.cost > 0.0 {
                spans.push(span(format!(" · {}", why::usd(spent.cost)), s.base));
            }
        }
        if dream.requests > 0 {
            spans.push(span(
                format!("  ☾ {}", why::tokens(dream.tokens.total())),
                s.dim,
            ));
        }
        spans.push(span("   no daily cap", s.dim));
        let from = since(s).filter(|f| Line::from(spans.clone()).width() + width(&f.content) <= w);
        spans.extend(from);
        return clip(spans, w);
    };
    let over = used >= limit;
    let pct = why::percent(used, limit);
    let value = format!("{} / {} (", fmt(used), fmt(limit));
    let slot = width(&format!("{} / {} (100%)", fmt(limit), fmt(limit))) + 2;
    let value_w = width(&value) + width(&format!("{pct}%)"));
    let bar_w = w
        .saturating_sub(width("today  ") + 1 + slot + 12)
        .clamp(8, 24);
    let eighths = |v: f64| match v / limit {
        f if f >= 1.0 => bar_w * 8,
        f => (f.max(0.0) * (bar_w * 8) as f64) as usize,
    };
    let (all, waking) = (eighths(used), eighths(used - dreamt));
    let mut spans = vec![label];
    let ink = if over { s.red } else { s.base };
    let dim_ink = if over { s.red } else { s.dim };
    spans.push(span("█".repeat(waking / 8), ink));
    let (full, part) = (all / 8 - waking / 8, all % 8);
    let part = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"][part];
    let tail_ink = if all == waking { ink } else { dim_ink };
    spans.push(span(format!("{}{part}", "█".repeat(full)), tail_ink));
    let drawn = all / 8 + usize::from(!part.is_empty());
    spans.push(span("·".repeat(bar_w - drawn), s.dim));
    spans.push(span(" ".repeat(1 + slot.saturating_sub(value_w)), s.base));
    spans.push(span(value, s.dim));
    spans.push(span(format!("{pct}%"), if over { s.red } else { s.base }));
    spans.push(span(")", s.dim));
    // what follows goes whole or not at all, what says act now first
    let mut tail = Vec::new();
    if over {
        tail.push(span("  ran out", s.red));
        tail.push(span(" · runs stop", s.dim));
    }
    if dreamt > 0.0 {
        tail.push(span(format!("  ☾ {}", fmt(dreamt)), s.dim));
    }
    tail.extend(since(s));
    let mut used_w: usize = spans.iter().map(|sp| width(&sp.content)).sum();
    for part in tail {
        if used_w + width(&part.content) > w {
            break;
        }
        used_w += width(&part.content);
        spans.push(part);
    }
    clip(spans, w)
}

/// The budget's day is UTC: when it began here, where that is not midnight.
fn since(s: Sty) -> Option<Span<'static>> {
    when::today_begins().map(|from| span(format!("  since {from}"), s.dim))
}

fn needs(n: usize) -> &'static str {
    if n == 1 { "needs you" } else { "need you" }
}

/// `stable`, `draft`, `deprecated`, or a dash when the concept says nothing.
fn concept_status(c: &Concept) -> &'static str {
    match c.status {
        Some(theseus_canon::Status::Stable) => "stable",
        Some(theseus_canon::Status::Draft) => "draft",
        Some(theseus_canon::Status::Deprecated) => "deprecated",
        None => "—",
    }
}

/// Who vouched for a concept last, and when.
fn verified(c: &Concept) -> String {
    match c.verified.last() {
        Some(v) => format!("verified {} {}", v.by, when::day(&v.at)),
        None => "unverified".into(),
    }
}
