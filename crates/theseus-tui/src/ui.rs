//! Drawing. Three colours: the background, ink (and ink dimmed toward the background), and the red
//! thread, which on work screens means "act now": a petition, a failure, a broken thread, a
//! correction. States read as block density: █ active · ▒ review or waiting · ░ done · ✗ failed,
//! and a settled concept carries no mark. The box is the brightest thing on every screen, so the
//! row under the cursor is only raised and bold; reverse video is for what is as small as a word:
//! the button, the command or the citation Enter acts on. What is chosen but not under the
//! cursor sits on the surface colour, bold; code lies on it too, plain.

mod acts;
mod before_yolo;
mod behind;
pub(crate) mod chat;
pub(crate) mod cites;
mod code;
mod first_goal;
mod fonts;
pub(crate) mod md;
mod models;
mod proposals;
mod question;
pub(crate) mod read;
mod rules;
mod session;
mod sheet;
pub(crate) mod status;
mod work;

use std::collections::BTreeSet;

use ratatui::Frame;
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use theseus_canon::Concept;
use theseus_lang::Lang;
use theseus_ledger::{Origin, PetitionId, Ref, Status, TaskStatus, disguises};
use unicode_segmentation::UnicodeSegmentation;

use crate::app::{self, Choice, DeckKey, Fresh, Prompt, Speaker, Tui, VIEWS, View};
use crate::art::{self, Ink};
use crate::entry::TAB;
use crate::model::{self, Item, WorldRow};
use crate::reader::{self, Cite, Exec, Health, Signer, Task, Watch};
use crate::record;
use crate::when;
use crate::why::{self, Mark};
use status::Place;

/// How it looks, and in which language it speaks.
#[derive(Clone, Copy)]
struct Sty {
    lang: Lang,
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
    fn new(ink: Ink, lang: Lang) -> Sty {
        let base = Style::new().fg(ink.ink).bg(ink.bg);
        Sty {
            lang,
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
/// From this many rows on every view says on top what it holds. Below, only until so much work was
/// done that one knows.
const ROOMY: u16 = 34;
const FAMILIAR: usize = 5;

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

/// Tells the cells apart that lie under the second half of a wide character. Nothing is sent for
/// them, so a frame that shows such a cell again must not find it unchanged: the terminal emptied
/// it when the wide character went.
fn mark_covered(buf: &mut Buffer) {
    let end = buf.content.len();
    let mut i = 0;
    while i < end {
        let cell = &buf.content[i];
        // only what takes more than one byte can take more than one column
        let covers = match cell.symbol().len() {
            0 | 1 => 1,
            _ => usize::from(cell.cell_width()).max(1),
        };
        for cell in &mut buf.content[(i + 1).min(end)..(i + covers).min(end)] {
            cell.underline_color = Color::Black;
        }
        i += covers;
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
fn elapsed(secs: i64, lang: Lang) -> String {
    match secs.max(0) / 60 {
        0 => lang.time.moment.into(),
        m if m < 60 => lang.time.short_minutes(&m),
        m if m < 24 * 60 => lang.time.hours(&(m / 60), (m % 60) as u32),
        m => lang.time.days(&(m / (24 * 60)), &(m % (24 * 60) / 60)),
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

/// Draws `rows` into `area`, scrolled so the marked rows show: all of them, or the last ones when
/// they do not fit, since what can be pressed comes last. Marked rows take `mark`, and a red
/// glyph keeps its red under it. What has a background of its own, a button, keeps it.
fn list(buf: &mut Buffer, area: Rect, rows: &[Row], mark: Style, s: Sty) {
    list_with(buf, area, rows, 0, mark, s);
}

/// Marks the row `y` of a list. A red glyph keeps its red, and a button its own background.
fn raise(buf: &mut Buffer, area: Rect, y: u16, mark: Style, s: Sty) {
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

/// The same, with the `below` rows under the marked ones in sight too.
fn list_with(buf: &mut Buffer, area: Rect, rows: &[Row], below: usize, mark: Style, s: Sty) {
    let h = usize::from(area.height);
    let at = rows.iter().position(|(_, m)| *m).unwrap_or(0);
    let end = rows.iter().rposition(|(_, m)| *m).unwrap_or(at) + below;
    let mut top = at.saturating_sub(h.saturating_sub(1).min(h * 2 / 3));
    if end >= top + h {
        top = (end + 1).saturating_sub(h);
    }
    // no empty rows under the end of the list
    top = top.min(rows.len().saturating_sub(h));
    for (i, (line, marked)) in rows.iter().skip(top).take(h).enumerate() {
        let y = area.y + i as u16;
        buf.set_line(
            area.x,
            y,
            &ellipsize(line, usize::from(area.width)),
            area.width,
        );
        if *marked {
            raise(buf, area, y, mark, s);
        }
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

/// Keys, each with what it does.
type Pairs = Vec<(String, String)>;

fn pairs(list: &[(&str, &str)]) -> Pairs {
    list.iter()
        .map(|(k, l)| ((*k).to_owned(), (*l).to_owned()))
        .collect()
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
            cell(&l.label, 9.max(width(&l.label)))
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
        if self.lay_out(f) {
            // what the line told of was seen in this very frame: it leaves its row to the talk now,
            // and not with the next key
            f.buffer_mut().reset();
            self.lay_out(f);
        }
        self.tell_of_light(f.buffer_mut());
    }

    /// Lays out one frame. Whether what is under way has to be told in another place now.
    fn lay_out(&mut self, f: &mut Frame) -> bool {
        // before the frame counts as drawn: what is new since the last one is in no row of it
        let glides = self.only_glides();
        if !glides {
            self.chat.kept = None;
            // so far it may have some: the frame is of this beat
            self.oars_shown.set(true);
            self.glint_shown.set(true);
        }
        self.drawn();
        if !glides {
            self.oars_shown.set(false);
            self.glint_shown.set(false);
        }
        self.shown.borrow_mut().clear();
        let area = f.area();
        let ink = self.ink();
        let s = Sty::new(ink, self.lang);
        let buf = f.buffer_mut();
        buf.set_style(area, s.base);
        self.chat.hidden = false;
        if self.chat.pick.is_some_and(|p| !self.choices().contains(&p)) {
            // what it was on is not there to pick any more
            self.chat.pick = None;
        }
        self.still_before_yolo();
        self.small = area.height < 12 || area.width < 40;
        if self.small {
            if let Some(a) = &self.before_yolo.asking {
                a.whole.set(Some(false));
            }
            buf.set_string(
                area.x,
                area.y,
                fit(self.lang.view.too_small, usize::from(area.width)),
                s.dim,
            );
            self.place = Place::Header;
            self.beats();
            return false;
        }
        // what is above the footer, and one row for it: a long notice pushes the rest up
        let whole = area;
        let low = (self.notice_lines(area).len() as u16).max(1);
        let area = Rect {
            height: area.height - (low - 1),
            ..area
        };
        // The footer already names this result. Do not repeat it above the draft.
        if self.notice.is_none()
            && let Some(task) = self.next_result()
        {
            self.saw_end(task.id);
        }
        self.place = self.tells(area);
        // the keys pick in the question before yolo now, and only its button looks so
        let s = match self.before_yolo.asking {
            Some(_) => Sty {
                sel: s.chosen,
                row: s.chosen,
                ..s
            },
            None => s,
        };
        if self.report_source().is_some() {
            // Read-only: leave the draft and its cursor behind the page.
            let top = self.top(buf, area, s);
            self.sheet_view(
                buf,
                Rect {
                    y: top,
                    height: area.bottom().saturating_sub(top + 1),
                    ..area
                },
                s,
            );
            self.footer(buf, whole, s);
            undisguise(buf);
            self.light_up(buf);
            mark_covered(buf);
            self.beats();
            return false;
        }
        let cursor = if self.connect.is_open() {
            self.models(buf, area, s)
        } else if self.at_home() {
            self.home(buf, area, s)
        } else {
            let bh = self.box_height(area);
            let top = self.top(buf, area, s);
            let line = u16::from(self.place == Place::Line);
            // the column of the header and the box; a narrow terminal has no margin to spare
            let column = match area.width < 60 {
                true => area,
                false => chat::column(area),
            };
            let free = area.height - (top - area.y) - 1 - bh;
            // the question before yolo pushes the view up, and the box stays where it is
            let asked = self.before_yolo_height(area, bh).min(free);
            let bh = bh + asked;
            let body = Rect {
                y: top,
                height: free - asked - line,
                ..column
            };
            match self.view {
                View::Chat => {}
                _ if self.work_open().is_some() => self.session_view(buf, body, s),
                _ if self.reads_a_talk() => self.talk_view(buf, body, s),
                _ if self.sheet().is_some() => self.sheet_view(buf, body, s),
                View::World => self.world_view(buf, body, s),
                View::Deck => self.deck_view(buf, body, s),
                View::Log => self.log_view(buf, body, s),
            }
            let cursor = if self.view == View::Chat {
                let body = Rect {
                    x: area.x,
                    width: area.width,
                    ..body
                };
                self.conversation(buf, body, bh, s)
            } else {
                let under = Rect {
                    y: body.y + body.height + line,
                    height: bh,
                    ..chat::column(area)
                };
                self.talk_box(buf, under, false, s)
            };
            // over whatever of the talk or the list of commands has the whole width
            let col = chat::column(area);
            match self.place {
                Place::Panel => self.panel(buf, area, top, s),
                Place::Line if self.commands().is_empty() => {
                    let told = self.told_in_short(usize::from(col.width), true, s);
                    let row = Rect {
                        y: body.y + body.height,
                        height: 1,
                        ..col
                    };
                    put(buf, row, 0, &told.unwrap_or_default());
                }
                _ => {}
            }
            cursor
        };
        // last: what its keys do hangs on what was just laid out
        self.footer(buf, whole, s);
        undisguise(buf);
        self.light_up(buf);
        mark_covered(buf);
        self.beats();
        self.light.cursor = Some(cursor);
        f.set_cursor_position(cursor);
        self.place != self.tells(area)
    }

    /// What stands on top of every screen but the opening one: the header and a rule. Returns the
    /// row under them.
    fn top(&mut self, buf: &mut Buffer, area: Rect, s: Sty) -> u16 {
        let header = Rect {
            height: if self.is_short(area) { 2 } else { 3 },
            ..chat::column(area)
        };
        self.header(buf, header, s);
        let under = area.y + header.height;
        rule(buf, chat::column(area), under, s.dim);
        under + 1
    }

    /// The header leaves out what was spent today.
    fn is_short(&self, area: Rect) -> bool {
        area.height < TALL || self.snap.today.is_none()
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
        // the talk says it at length
        if let Some(t) = self.ground.now.as_ref().filter(|_| self.view != View::Chat) {
            out.push(span(format!("✗ {}   ", t.brief(self.lang)), s.red));
        }
        match &self.reader.health {
            Health::Ok => {}
            // nothing was started yet: the views say so themselves
            Health::Missing => {}
            Health::Error(e) => out.push(span(self.lang.view.no_records(&e.is(self.lang)), s.red)),
        }
        if let Some(e) = &self.world_error {
            out.push(span(self.lang.view.no_world(&e), s.red));
        }
        if let Some(first) = self.broken.first() {
            let more = match self.broken.len() - 1 {
                0 => String::new(),
                n => self.lang.view.and_more(&n),
            };
            out.push(span(format!("⚑ {}{more}", first.is(self.lang)), s.red));
        }
        (!out.is_empty()).then(|| Line::from(out))
    }

    /// The project, or what is wrong with the records; the views; today's spend, where there is
    /// room. Where nothing else on the screen tells of what is under way, also what is being worked
    /// on, how many work and what needs you. The oars move only while a crew rows.
    fn header(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let w = usize::from(area.width);
        let here = self.place == Place::Header;
        let mut state = Vec::new();
        let working = self.working();
        if here && working > 0 {
            state.push(span(
                format!("{} {}", self.oars(), self.lang.view.working(&working)),
                s.dim,
            ));
        }
        let open = self.needs_you();
        if here && open > 0 {
            if working > 0 {
                state.push(span("   ", s.base));
            }
            state.push(span(
                format!("⚑ {}", self.lang.view.wants_you(open)),
                if self.asks_anew() { s.flash } else { s.red },
            ));
        }
        let spent = area.height < 3 && self.snap.today.as_ref().is_some_and(over);
        if spent && (!here || state.is_empty()) {
            state.push(span(self.lang.view.out, s.red));
        }
        let state = Line::from(state);
        let left = w.saturating_sub(state.width() + 2);
        let name = self.project.clone().unwrap_or_else(|| self.world_title());
        let mut top = vec![span(name, s.bold)];
        let room = left.saturating_sub(width(&top[0].content) + 3);
        if let Some(wrong) = self.trouble(s) {
            top.push(span("   ", s.base));
            top.extend(wrong.spans);
        } else if here
            && room >= 12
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
        let active = &self.snap.active;
        let task = self.snap.task(*active.last()?)?;
        let more = match active.len() - 1 {
            0 => String::new(),
            n => self.lang.view.more_work(&n),
        };
        let title = fit(task.called(self.lang), max.saturating_sub(width(&more)));
        let goal = self
            .bundle
            .read(&task.serves)
            .filter(|c| !c.is_vision())
            .map(|c| self.lang.view.aims(&why::title(c)))
            .filter(|goal| width(&title) + width(&more) + width(goal) <= max);
        let mut spans = vec![span(title, s.base), span(more, s.dim)];
        spans.extend(goal.map(|g| span(g, s.dim)));
        Some(Line::from(spans))
    }

    /// A view with nothing in it yet: what will be here, and what to say to Theseus to get it.
    fn empty(&self, buf: &mut Buffer, area: Rect, view: View, s: Sty) {
        let (what, say) = match view {
            View::Deck => (self.lang.view.no_work, self.lang.view.say_work),
            View::Log | View::Chat => (self.lang.view.no_history, self.lang.view.say_something),
            View::World => (self.lang.view.no_knowledge, self.lang.view.say_read),
        };
        let hidden = { self.ground.now.as_ref() }.filter(|t| t.hides_the_past());
        let what = match &self.git.error {
            _ if view == View::Log && hidden.is_some() => {
                let why = hidden.map_or("", |t| t.brief(self.lang));
                self.lang.view.no_past(&why)
            }
            Some(e) if view == View::Log => self.lang.view.no_changes(&e),
            None if view == View::Log && self.git.first() => self.lang.view.reading.into(),
            _ => what.to_owned(),
        };
        let w = usize::from(area.width);
        let mut lines: Vec<Line> = wrap(&what, w)
            .into_iter()
            .map(|l| Line::from(span(l, s.base)))
            .collect();
        let next = wrap(say, w);
        if lines.len() + next.len() < usize::from(area.height) {
            lines.push(Line::default());
        }
        lines.extend(next.into_iter().map(|l| Line::from(span(l, s.dim))));
        for (i, line) in lines.iter().enumerate() {
            put(buf, area, i as u16, line);
        }
    }

    // ── World ───────────────────────────────────────────────────────────────────

    /// What the view holds, on top of it: always where there is room, on a small screen until one
    /// has seen some work done, and never on the smallest. Returns what is left of `area`.
    fn intro(&self, buf: &mut Buffer, area: Rect, text: &str, s: Sty) -> Rect {
        let talks = &self.snap.talks;
        let ended = |t: &&Task| t.status == TaskStatus::Done && !talks.contains(&t.id);
        let known = self.snap.tasks.iter().filter(ended).nth(FAMILIAR - 1);
        let room = buf.area.height;
        if room < TALL || room < ROOMY && known.is_some() {
            return area;
        }
        let lines = wrap(text, usize::from(area.width).saturating_sub(1));
        for (i, line) in lines.iter().enumerate() {
            let line = Line::from(span(format!(" {line}"), s.dim));
            put(buf, area, i as u16, &line);
        }
        let used = (lines.len() as u16 + 1).min(area.height);
        Rect {
            y: area.y + used,
            height: area.height - used,
            ..area
        }
    }

    /// One list of what is written down, by its kind.
    fn world_view(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let rows = self.world_rows();
        if rows.is_empty() {
            return self.empty(buf, area, View::World, s);
        }
        let text = self.lang.view.world_intro;
        let area = self.intro(buf, area, text, s);
        let at = self.world_index(&rows);
        self.world.at = rows.get(at).map(app::world_key);
        let w = usize::from(area.width);
        let h = usize::from(area.height);
        let mut lines: Vec<Row> = Vec::new();
        // the rows that can be in sight with the one under the cursor
        for (i, r) in rows
            .iter()
            .enumerate()
            .skip(at.saturating_sub(h))
            .take(2 * h)
        {
            let line = match r {
                WorldRow::Group { ty, count, open } => {
                    if !lines.is_empty() {
                        lines.push((Line::default(), false));
                    }
                    let mut line = vec![span(format!(" {}", why::called_type(ty)), s.bold)];
                    line.push(span(format!(" {count}"), s.dim));
                    if !open {
                        line.push(span(self.lang.view.folded, s.dim));
                    }
                    clip(line, w)
                }
                WorldRow::Concept { id } => {
                    let c = self.bundle.read(id);
                    let state = c.map_or("", |c| concept_word(c, self.lang));
                    let gap = if state.is_empty() {
                        0
                    } else {
                        width(state) + 2
                    };
                    let room = w.saturating_sub(4 + gap);
                    let title = fit_title(c.map_or(id.as_str(), why::title), room);
                    let about = c.and_then(|c| c.description.as_deref()).map(md::flat);
                    let left = room.saturating_sub(width(&title) + 2);
                    let about = about.filter(|_| left > 12).map(|a| fit(&a, left));
                    let about = about.map_or_else(String::new, |a| format!("  {a}"));
                    let used = 3 + width(&title) + width(&about) + width(state) + 1;
                    Line::from(vec![
                        span(format!("   {title}"), s.base),
                        span(about, s.dim),
                        span(" ".repeat(w.saturating_sub(used)), s.base),
                        span(state, s.dim),
                    ])
                }
            };
            lines.push((line, i == at));
        }
        list(buf, area, &lines, self.at(s), s);
    }

    // ── Deck ────────────────────────────────────────────────────────────────────

    /// What needs you first, each petition a card: the whole question, then the keys that
    /// answer it. Then the work.
    fn deck_view(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let keys = self.deck_rows();
        if keys.is_empty() && self.answered.is_empty() && self.proposals.decided.is_empty() {
            return self.empty(buf, area, View::Deck, s);
        }
        // the cursor stays on what it is on, however the rows move
        let sel = self.deck_at(&keys);
        self.deck = sel;
        self.deck_whole = None;
        if self.proposal_page(buf, area, sel, s) {
            return;
        }
        let text = self.lang.view.work_intro;
        let area = self.intro(buf, area, text, s);
        let w = usize::from(area.width);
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
                    span(self.lang.view.needs_you, s.bold),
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
            let mut question = md::lines(p.question.is(self.lang), s.base, w.saturating_sub(3), s);
            // on a small screen the choices stay in sight, and the end of a long question gives way
            let room = usize::from(area.height)
                .saturating_sub(choices.len())
                .max(1);
            // a line and a button end with their row
            let mut options = self.snap.options(p.id).iter();
            if here
                && question.len() + choices.len() <= usize::from(area.height)
                && question.iter().all(|l| l.width() <= w.saturating_sub(3))
                && options.all(|o| width(o) <= w.saturating_sub(4))
            {
                self.deck_whole = Some(p.id);
            }
            if here && question.len() > room {
                question.truncate(room);
                if let Some(last) = question.last_mut() {
                    let said = fit(&last.to_string(), w.saturating_sub(18));
                    *last = span(self.lang.view.f1_shows(&said), s.base).into();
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
            let text = self.lang.view.answered(
                &p.answer.as_deref().unwrap_or(""),
                &p.question.is(self.lang),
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
        below = below.max(self.work_rows(&mut rows, sel, w, s));
        list_with(buf, area, &rows, below, self.at(s), s);
    }

    // ── Log ─────────────────────────────────────────────────────────────────────

    /// One list of what happened, the newest at its end, with a heading for each day.
    fn log_view(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let watches = self.watches();
        let Some(wi) = self.watch_index(&watches) else {
            return self.empty(buf, area, View::Log, s);
        };
        let text = self.lang.view.history_intro;
        let area = self.intro(buf, area, text, s);
        let h = usize::from(area.height);
        let sel = self.item_at(&watches[wi]);
        if let Some(item) = sel {
            self.select_item(&watches[wi], item);
        }
        self.log.width = usize::from(area.width);
        self.log.rows = cites::rows_in(h);
        if let Some(Item::Entry(i)) = sel {
            // nothing is chosen that does not show
            self.log.cite = self.log.cite.min(self.last_cite(i));
        }
        let rows = self.rows_around(&watches, wi, sel, (usize::from(area.width), h), s);
        let here = |(_, e): &(Line, Option<Item>)| sel.is_some() && *e == sel;
        let first = rows.iter().position(here).unwrap_or(0);
        let last = rows.iter().rposition(here).unwrap_or(0);
        let mut top = first.saturating_sub(h * 2 / 3);
        if last >= top + h {
            top = first.min(last + 1 - h);
        }
        // the end of the list stays at the end of the screen
        top = top.min(rows.len().saturating_sub(h));
        // the heading of the first day is in sight with its first line
        if first <= h && last < h {
            top = 0;
        }
        self.log.over = (0, 0);
        if last - first >= h && h > 0 {
            // longer than the window: ↑ and ↓ go through it
            let more = last + 1 - h - first;
            self.log.scroll = self.log.scroll.min(more);
            self.log.over = (self.log.scroll, more - self.log.scroll);
            top = first + self.log.scroll;
        }
        let mark = self.at(s);
        for (k, row) in rows.iter().skip(top).take(h).enumerate() {
            let y = area.y + k as u16;
            buf.set_line(area.x, y, &row.0, area.width);
            if here(row) {
                raise(buf, area, y, mark, s);
            }
        }
        // what arrived is seen once it is on screen; what landed below says so, on a row of its own
        let entry = |r: &(Line, Option<Item>)| match r.1 {
            Some(Item::Entry(i)) => Some(self.snap.log[i].id),
            _ => None,
        };
        let end = (top + h).min(rows.len());
        let cut = end < rows.len() && h > 1;
        let seen = |end: usize| {
            rows[top..end]
                .iter()
                .filter_map(entry)
                .collect::<BTreeSet<_>>()
        };
        let mut left = &self.log.unseen - &seen(end);
        if !left.is_empty() && cut {
            left = &self.log.unseen - &seen(end - 1);
            let tag = Line::from(vec![
                span("↓ ", s.dim),
                span(self.lang.view.new(&left.len()), s.bold),
                span(" · ", s.dim),
                span("End", s.bold),
                span(self.lang.view.latest, s.dim),
            ]);
            let tw = tag.width() as u16;
            let y = area.y + area.height - 1;
            buf.set_string(area.x, y, " ".repeat(usize::from(area.width)), s.base);
            buf.set_line(area.x + area.width.saturating_sub(tw), y, &tag, tw);
        }
        self.log.unseen = left;
    }

    /// The item `sel` of the day `wi`, with all that can be in sight before and after it on a
    /// screen of `h` rows. What is further off is not laid out: a log only ever grows.
    fn rows_around(
        &self,
        watches: &[model::WatchGroup],
        wi: usize,
        sel: Option<Item>,
        (w, h): (usize, usize),
        s: Sty,
    ) -> Vec<(Line<'static>, Option<Item>)> {
        let at = watches[wi].items.iter().position(|i| Some(*i) == sel);
        let at = at.unwrap_or(0);
        let (mut day, mut first) = (wi, at);
        let (mut above, mut n) = (Vec::new(), 0);
        while n <= h && (first > 0 || day > 0) {
            if first == 0 {
                day -= 1;
                first = watches[day].items.len();
            }
            let from = first.saturating_sub(1);
            let rows = self.day_rows(watches, day, from..first, None, w, s);
            first = from;
            n += rows.len();
            above.push(rows);
        }
        let mut rows: Vec<_> = above.into_iter().rev().flatten().collect();
        rows.extend(self.day_rows(watches, wi, at..at + 1, sel, w, s));
        let own = rows.len();
        let (mut day, mut next) = (wi, at + 1);
        while rows.len() <= own + h {
            if next >= watches[day].items.len() {
                (day, next) = (day + 1, 0);
                if day == watches.len() {
                    break;
                }
            }
            rows.extend(self.day_rows(watches, day, next..next + 1, None, w, s));
            next += 1;
        }
        rows
    }

    /// The rows of some items of the day `wi` of `watches`, `sel` with its cursor. The heading
    /// comes with the first of them.
    fn day_rows(
        &self,
        watches: &[model::WatchGroup],
        wi: usize,
        items: std::ops::Range<usize>,
        sel: Option<Item>,
        w: usize,
        s: Sty,
    ) -> Vec<(Line<'static>, Option<Item>)> {
        let group = &watches[wi];
        let fixes = &self.snap.fixes;
        let night = group.watch == Watch::Night;
        let (sym, name) = if night {
            ("☾", self.lang.view.night)
        } else {
            ("☀", self.lang.view.day)
        };
        let on = |item: Item| {
            when::day(match item {
                Item::Entry(i) => &self.snap.log[i].at,
                Item::Change(k) => &self.git.changes[k].at,
                Item::Ended(k) => &self.snap.ended[k].at,
            })
        };
        // a watch keeps its UTC day; what is said is the date on the operator's clock
        let first = (group.items.first()).map_or_else(|| group.day.clone(), |i| on(*i));
        let above = wi.checked_sub(1).map(|i| &watches[i]);
        let last = wi + 1 == watches.len();
        let goes_on = above.is_some_and(|a| {
            a.watch == group.watch && a.items.last().is_some_and(|i| on(*i) == first)
        });
        let mut title = format!(" · {sym} {name}");
        if let Some(e) = &self.git.error {
            title.push_str(&self.lang.view.changes_unread(&e));
        } else if last && wi == 0 && self.git.more {
            title.push_str(self.lang.view.changes_older);
        }
        let title = vec![
            span(format!(" {}", when::label(&first, self.lang)), s.bold),
            span(title, s.dim),
        ];
        let mut rows: Vec<(Line<'static>, Option<Item>)> = Vec::new();
        if items.start == 0 && !goes_on {
            if wi > 0 {
                rows.push((Line::default(), None));
            }
            rows.push((clip(title, w), None));
        }
        let cursor = self.cursor(s);
        let before = items.start.checked_sub(1).map(|i| on(group.items[i]));
        let mut date = before.unwrap_or(first);
        for &item in group.items.get(items).unwrap_or_default() {
            crate::table::looked_at();
            let selected = sel == Some(item);
            let on = on(item);
            if on != date {
                rows.push((
                    Line::from(span(format!(" {}", when::label(&on, self.lang)), s.dim)),
                    None,
                ));
                date = on;
            }
            let i = match item {
                Item::Entry(i) => i,
                Item::Change(k) => {
                    let at = selected.then_some(cursor);
                    let change = sheet::change_rows(&self.git.changes[k], &self.bundle, at, w, s);
                    rows.extend(change.into_iter().map(|l| (l, Some(item))));
                    continue;
                }
                Item::Ended(k) => {
                    let ended = &self.snap.ended[k];
                    let told = (self.snap.task(ended.task))
                        .map_or_else(Vec::new, |t| sheet::ended_rows(t, ended, selected, w, s));
                    rows.extend(told.into_iter().map(|l| (l, Some(item))));
                    continue;
                }
            };
            let e = &self.snap.log[i];
            let captain = e.signer == Signer::Captain;
            let plain = record::plainly(e, &self.snap, &self.bundle, self.lang);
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
                lead.push(span(
                    self.lang.view.correction,
                    s.red.add_modifier(Modifier::BOLD),
                ));
                lead.push(span(format!("↑{when} — "), s.dim));
            }
            let lead_w: usize = lead.iter().map(|sp| width(&sp.content)).sum();
            let room = w.saturating_sub(8);
            // spaces that are not Markdown's keep the room of what leads the first row
            let text = format!(
                "{}{}",
                "\u{a0}".repeat(lead_w),
                plain.as_ref().map_or(e.text.is(self.lang), |p| &p.text)
            );
            let mut text_lines = md::lines(&text, text_style, room, s);
            // the forward link to the correction goes on the last line, or on a line of its own
            let link = struck.map(|by| {
                let ids: Vec<String> = by.iter().map(ToString::to_string).collect();
                self.lang.view.corrected(&ids.join(", "))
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
            if let Some(under) = self.cited(e, selected, &bar, w, s) {
                rows.extend(under.into_iter().map(|l| (l, Some(item))));
                continue;
            }
            // citations, then who signed it, beside them
            let mut cites = vec![bar.clone(), span("       ", s.base)];
            let mut used = 8;
            for (k, c) in e.cites.iter().enumerate() {
                let mut style = s.dim;
                // what is told in plain words names its record behind why
                let text = match plain {
                    Some(_) => self.lang.view.why.to_owned(),
                    None => format!("[{c}]"),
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
                }
                cites.push(span(text, style));
                cites.push(span(" ", s.base));
            }
            let sig = match plain {
                Some(p) if p.yours => self.lang.view.by_you.to_owned(),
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
        }
        rows
    }

    // ── Console and footer ──────────────────────────────────────────────────────

    /// The keys that do something right now, where the cursor is.
    pub(crate) fn keys(&self) -> Vec<(String, String)> {
        if self.connect.is_open() {
            return self.models_keys();
        }
        if let Some(keys) = self.before_yolo_keys() {
            return keys;
        }
        let esc = match self.console.prompt.is_open() {
            true => self.lang.keys.clear,
            false => self.lang.keys.aside,
        };
        match self.commands().len() {
            0 => {}
            1 => return pairs(&[("Enter", self.lang.keys.run), ("Esc", esc)]),
            _ => {
                return pairs(&[
                    ("↑↓", self.lang.keys.choose),
                    ("Enter", self.lang.keys.run),
                    ("Esc", esc),
                ]);
            }
        }
        if self.typing() {
            return match self.console.prompt {
                p if p.talks() && self.console.line.text.starts_with('/') => {
                    return pairs(&[("Enter", self.lang.keys.run), ("Esc", esc)]);
                }
                Prompt::Change(_) => pairs(&[
                    ("Enter", self.lang.keys.on_card),
                    ("Esc", self.lang.keys.aside),
                ]),
                Prompt::Say if self.awaits_agreement() => pairs(&[
                    ("Enter", self.lang.keys.decides_nothing),
                    ("Esc", self.lang.keys.clear),
                ]),
                Prompt::Say | Prompt::About(_) => pairs(&[
                    ("Enter", self.lang.keys.send),
                    ("Alt+Enter", self.lang.keys.new_line),
                    ("Esc", self.lang.keys.clear),
                ]),
                Prompt::Discuss(_) | Prompt::DiscussChange(_) => pairs(&[
                    ("Enter", self.lang.keys.stays_open),
                    ("Esc", self.lang.keys.aside),
                ]),
                Prompt::Reject(_) => pairs(&[
                    ("Enter", self.lang.keys.read_send),
                    ("PgUp PgDn", self.lang.keys.read),
                    ("Esc", self.lang.keys.aside),
                ]),
                Prompt::Answer(_) => pairs(&[
                    ("Enter", self.lang.keys.read_send),
                    ("Esc", self.lang.keys.aside),
                ]),
                Prompt::Correct(_) => pairs(&[
                    ("Enter", self.lang.keys.correct_it),
                    ("Esc", self.lang.keys.aside),
                ]),
            };
        }
        if let Some(keys) = self.sheet_keys() {
            return keys;
        }
        match self.view {
            View::Chat if self.on_fonts() => pairs(&[
                ("Enter", self.lang.keys.do_it),
                ("←→", self.lang.keys.choose),
                ("Esc", self.lang.keys.leave_it),
            ]),
            View::Chat if self.at_home() => {
                let enter = match self.blocked() {
                    Some(_) if self.example.is_none() => self.connects(),
                    _ => self.lang.keys.send,
                };
                pairs(&[
                    ("Enter", enter),
                    ("↑↓", self.lang.keys.examples),
                    ("/", self.lang.keys.commands),
                ])
            }
            View::Chat if !self.goal_choices().is_empty() => {
                let esc = match &self.opener {
                    _ if self.speaking.is_some() => Some(self.lang.keys.stop),
                    Some(o) if o.offered => Some(self.lang.keys.leave_it),
                    _ => self.can_step_back().then_some(self.lang.keys.back),
                };
                let enter = if self.chat.hidden {
                    self.lang.keys.show_it
                } else {
                    self.lang.keys.pick
                };
                let mut out = pairs(&[("↑↓", self.lang.keys.choose), ("Enter", enter)]);
                out.extend(esc.map(|does| pairs(&[("Esc", does)])).unwrap_or_default());
                out.extend(pairs(&[("/", self.lang.keys.commands)]));
                out
            }
            View::Chat => {
                let mut out = match self.chat.pick {
                    Some(_) if self.chat.hidden => pairs(&[
                        ("Enter", self.lang.keys.show_it),
                        ("Esc", self.lang.keys.leave_it),
                    ]),
                    Some(Choice::Reply(..) | Choice::Send | Choice::Verdict(..)) => pairs(&[
                        ("←→", self.lang.keys.choose),
                        ("Enter", self.lang.keys.answer_final),
                        ("Esc", self.lang.keys.leave_it),
                    ]),
                    Some(Choice::Open(t)) if self.work_beside() && self.chat.shows == Some(t) => {
                        pairs(&[
                            ("←→", self.lang.keys.choose),
                            ("Enter", self.lang.keys.its_page),
                            ("Esc", self.lang.keys.the_list),
                        ])
                    }
                    Some(Choice::Open(_)) => pairs(&[
                        ("←→", self.lang.keys.choose),
                        ("Enter", self.lang.keys.open),
                        ("Esc", self.lang.keys.leave_it),
                    ]),
                    Some(c) if c.reads() || c == Choice::AllHelp => pairs(&[
                        ("←→", self.lang.keys.choose),
                        ("Enter", self.lang.keys.read_it),
                        ("Esc", self.lang.keys.leave_it),
                    ]),
                    Some(_) => pairs(&[
                        ("←→", self.lang.keys.choose),
                        ("Enter", self.lang.keys.do_it),
                        ("Esc", self.lang.keys.leave_it),
                    ]),
                    None if self.hushed => Vec::new(),
                    None if self.speaking.is_some() => pairs(&[("Esc", self.lang.keys.stop)]),
                    None if self.blocked().is_some() => pairs(&[("Enter", self.connects())]),
                    None => pairs(&[("Enter", self.lang.keys.send)]),
                };
                if self.choices().len() < 2 && self.chat.pick.is_some() {
                    out.retain(|(key, _)| key != "←→");
                }
                // the most useful first: a narrow footer drops the last
                if self.chat.pick.is_none() && !self.choices().is_empty() {
                    out.extend(pairs(&[("←→", self.lang.keys.choose)]));
                }
                // beside the talk it is named already
                if self.place == Place::Header && self.snap.open_petitions().next().is_some() {
                    out.extend(pairs(&[(View::Deck.key(), self.lang.keys.answer_flag)]));
                }
                if self.chat.pick.is_none() {
                    out.extend(pairs(&[("/", self.lang.keys.commands)]));
                }
                if self.chat.rows > self.chat.height {
                    let keys = match self.chat.pick {
                        Some(_) => "PgUp PgDn",
                        None => "↑↓",
                    };
                    out.extend(pairs(&[(keys, self.lang.keys.scroll)]));
                }
                out
            }
            View::World => {
                let rows = self.world_rows();
                let enter = match rows.get(self.world_index(&rows)) {
                    Some(WorldRow::Group { open: true, .. }) => self.lang.keys.fold,
                    Some(WorldRow::Group { .. }) => self.lang.keys.unfold,
                    Some(_) => self.lang.keys.open,
                    None => return pairs(&[("Esc", self.lang.keys.back)]),
                };
                let mut out = pairs(&[("Enter", enter), ("↑↓", self.lang.keys.go)]);
                out.truncate(rows.len());
                out
            }
            View::Deck => {
                let rows = self.deck_rows();
                let acts = match self.deck_at(&rows) {
                    Some(DeckKey::Proposal(p)) => return self.proposal_keys(p),
                    Some(DeckKey::Petition(p)) => self.deck_choices(p).len(),
                    Some(DeckKey::Work(task)) => self.work_acts(task).len(),
                    Some(_) => 0,
                    None => return Vec::new(),
                };
                let enter = match self.answer {
                    None => {
                        let mut out =
                            pairs(&[("Enter", self.lang.keys.open), ("↑↓", self.lang.keys.go)]);
                        if acts > 0 {
                            out.extend(pairs(&[("←→", self.lang.keys.choose)]));
                        }
                        return out;
                    }
                    Some(Choice::Why(_)) => self.lang.keys.why,
                    Some(c) if !self.decides_here(c) => self.lang.keys.read_first,
                    Some(Choice::Reply(..)) => self.lang.keys.answer_final,
                    Some(Choice::Other(_) | Choice::Discuss(_)) => self.lang.keys.write,
                    Some(_) => self.lang.keys.do_it,
                };
                let mut out = pairs(&[
                    ("Enter", enter),
                    ("←→", self.lang.keys.choose),
                    ("Esc", self.lang.keys.leave_it),
                ]);
                if acts < 2 {
                    out.remove(1);
                }
                out
            }
            View::Log => {
                let watches = self.watches();
                let Some(w) = self.watch_index(&watches) else {
                    return Vec::new();
                };
                let Some(item) = self.item_at(&watches[w]) else {
                    return Vec::new();
                };
                let mut out = pairs(&[("Enter", self.lang.keys.open), ("↑↓", self.lang.keys.go)]);
                if watches.iter().map(|g| g.items.len()).sum::<usize>() < 2
                    && self.log.over == (0, 0)
                {
                    out.truncate(1);
                }
                if let Item::Entry(i) = item {
                    if self.cites_fold(i) {
                        let does = match self.log.unfolded {
                            true => self.lang.keys.fold,
                            false => self.lang.keys.unfold,
                        };
                        out.splice(1..1, pairs(&[("Ctrl+O", does)]));
                    }
                    if self.last_cite(i) > 0 {
                        out.extend(pairs(&[("←→", self.lang.keys.which_record)]));
                    }
                    out.extend(pairs(&[("Ctrl+E", self.lang.keys.correct)]));
                }
                if watches.len() > 1 {
                    out.extend(pairs(&[("PgUp PgDn", self.lang.keys.day)]));
                }
                if watches.last().and_then(|g| g.items.last()) != Some(&item) {
                    out.extend(pairs(&[("End", self.lang.keys.latest)]));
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
        if self.report_source().is_some() {
            put(
                buf,
                row(last),
                0,
                &clip(
                    keys_line(
                        &pairs(&[
                            ("Esc", self.lang.keys.back),
                            ("F7", self.lang.keys.original_talk),
                            ("↑↓", self.lang.keys.scroll),
                        ]),
                        s,
                    ),
                    w,
                ),
            );
            return;
        }
        if let Some(task) = self.next_result() {
            let more = match self.results.len() {
                1 => String::new(),
                n => format!(" +{}", n - 1),
            };
            let key = if w >= 50 {
                format!("F6 {}", self.lang.keys.open)
            } else {
                "F6".into()
            };
            let label = format!(
                "{key}{more} · {} · {} · ",
                self.lang.keys.other_talk,
                task.stands(self.lang)
            );
            let title = crate::entry::one_line(&task.title);
            let title = fit(&title, w.saturating_sub(width(&label)));
            put(
                buf,
                row(last),
                0,
                &Line::from(vec![span(label, s.dim), span(title, s.bold)]),
            );
            return;
        }
        let (keys, end) = self.hints(w, s);
        put(buf, row(last), 0, &clip(keys_line(&keys, s), w));
        let right = Line::from(keys_line(&end, s));
        let rw = right.width() as u16;
        buf.set_line(col.x + col.width.saturating_sub(rw), last, &right, rw);
    }

    /// The keys the footer has room for in `w` columns: what can be done here, and at its other
    /// end what can be done everywhere.
    fn hints(&self, w: usize, s: Sty) -> (Pairs, Pairs) {
        let keys = self.keys();
        let wide = |p: &[(String, String)]| Line::from(keys_line(p, s)).width();
        // while a model is connected, Tab is the list's
        let views = if self.connect.is_open() {
            "F1-F5"
        } else {
            "Tab"
        };
        let ends = [
            pairs(&[
                (views, self.lang.keys.views),
                ("Ctrl+C", self.lang.keys.quit),
            ]),
            pairs(&[(views, self.lang.keys.views)]),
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
        let end = end.to_vec();
        (keys.into_iter().take(n).collect(), end)
    }

    /// The names of the keys in the footer of a window `w` columns wide.
    #[cfg(any(test, feature = "walk"))]
    pub(crate) fn hints_shown(&self, w: u16) -> Vec<String> {
        let col = chat::column(Rect::new(0, 0, w, 1));
        let (keys, end) = self.hints(col.width.into(), Sty::new(self.ink(), self.lang));
        keys.into_iter().chain(end).map(|(key, _)| key).collect()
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
    let label = span(s.lang.spend.today, s.dim);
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
            spans.push(span(s.lang.spend.nothing, s.dim));
        } else {
            spans.push(span(
                s.lang.spend.tokens(&why::tokens(spent.tokens.total())),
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
        spans.push(span(s.lang.spend.no_cap, s.dim));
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
        .saturating_sub(width(s.lang.spend.today) + 1 + slot + 12)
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
        tail.push(span(s.lang.spend.ran_out, s.red));
        tail.push(span(s.lang.spend.runs_stop, s.dim));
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
    when::today_begins(s.lang).map(|from| span(s.lang.spend.since(&from), s.dim))
}

/// What a list says about a concept that is not settled.
fn concept_word(c: &Concept, lang: Lang) -> &'static str {
    match c.status {
        _ if let Some(over) = why::over(c, lang) => over,
        Some(theseus_canon::Status::Draft) => lang.stand.draft,
        Some(theseus_canon::Status::Deprecated) => lang.stand.no_longer,
        _ => "",
    }
}

/// How far a goal reaches and where it stands: what matters about it more than whether its page
/// was vouched for.
fn goal_stands(c: &Concept, lang: Lang) -> Option<String> {
    let reach = match c.horizon.as_deref() {
        _ if c.is_vision() || !c.is_type("Goal") => return None,
        Some("voyage") => lang.page.days,
        Some("epoch") => lang.page.long_term,
        _ => "",
    };
    Some(format!(
        "{reach}{}",
        why::over(c, lang).unwrap_or(lang.stand.under_way)
    ))
}

/// How settled a concept is, or how a goal ended, in a word.
fn concept_status(c: &Concept, lang: Lang) -> &'static str {
    match c.status {
        _ if let Some(over) = why::over(c, lang) => over,
        Some(theseus_canon::Status::Stable) => lang.stand.settled,
        Some(theseus_canon::Status::Draft) => lang.stand.draft,
        Some(theseus_canon::Status::Deprecated) => lang.stand.no_longer,
        None => lang.stand.unsaid,
    }
}

/// Who vouched for a concept last, and when.
fn verified(c: &Concept, lang: Lang) -> String {
    match c.verified.last() {
        Some(v) => {
            let by = v.by.strip_prefix("human:").unwrap_or(&v.by);
            lang.page
                .confirmed(&by, &when::label(&when::day(&v.at), lang))
        }
        None => lang.page.unconfirmed.into(),
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    use theseus_ledger::Ledger;

    use super::*;
    use crate::table::{Quiet, looks};
    use crate::{TuiOptions, model::Item};

    #[test]
    fn what_was_under_a_wide_character_is_drawn_when_it_shows_again() {
        let button = Style::new().bg(Color::Blue);
        let frame = |text: &str| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 5, 1));
            buf.set_string(0, 0, text, button);
            buf.set_style(buf.area, button);
            mark_covered(&mut buf);
            buf
        };
        // the last column was the second half of a character, and is a space now
        let (was, now) = (frame("ab가"), frame("a나 "));
        let sent: Vec<u16> = was.diff_iter(&now).map(|(x, _, _)| x).collect();
        assert_eq!(sent, [1, 3]);
        assert_eq!(now.diff_iter(&frame("a나 ")).count(), 0);
    }

    /// History over a ledger of `n` entries, ten a day.
    fn history(dir: &std::path::Path, n: usize) -> Tui {
        let db = dir.join(format!("log-{n}.sqlite"));
        drop(Ledger::open(&db).unwrap());
        let conn = rusqlite::Connection::open(&db).unwrap();
        let sql = format!(
            "BEGIN;
             INSERT INTO executions (id, code, code_hash, status, origin, plank_set, role)
               VALUES (1, '1', 'h', 'done', 'waking', '{{}}', 'crew');
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {n})
             INSERT INTO logbook (id, at, watch, kind, text, cites, signer, dream, corrects,
                                  execution_id, seq)
               SELECT i, strftime('%Y-%m-%dT%H:%M:%fZ', '2026-01-01', '+' || (i * 144) || ' minutes'),
                 'day', 'note', replace(printf('%.*c', 1 + i % 60, 'x'), 'x', 'pear ') || i,
                 '[\"exec:1\"]', 'crew:shipwright', 0, iif(i % 7 = 0, i - 3, NULL), 1, i FROM n;
             COMMIT;"
        );
        conn.execute_batch(&sql).unwrap();
        let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        let mut opts = TuiOptions::new(&db, world, Box::new(Quiet));
        opts.motion = false;
        let mut tui = Tui::new(opts).unwrap();
        tui.go(View::Log);
        tui
    }

    #[test]
    fn a_long_history_is_no_more_work_than_a_short_one() {
        let dir = tempfile::tempdir().unwrap();
        let count = |n: usize| {
            let mut tui = history(dir.path(), n);
            let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
            [KeyCode::End, KeyCode::Up, KeyCode::PageUp].map(|code| {
                looks(|| {
                    tui.key(KeyEvent::from(code));
                    term.draw(|f| tui.render(f)).unwrap();
                })
            })
        };
        let (short, long) = (count(300), count(1500));
        for (short, long) in short.into_iter().zip(long) {
            assert!(short >= 5, "the entries are there: {short}");
            assert!(long <= short + 10, "{short}, {long}");
        }
    }

    #[test]
    fn what_is_laid_out_around_the_cursor_is_a_piece_of_the_whole_history() {
        let dir = tempfile::tempdir().unwrap();
        let tui = history(dir.path(), 60);
        let (watches, s, h) = (tui.watches(), Sty::new(tui.ink(), tui.lang), 12);
        let text = |rows: &[(Line, Option<Item>)]| -> Vec<String> {
            rows.iter().map(|(l, _)| l.to_string()).collect()
        };
        assert!(watches.len() > 5);
        for (day, group) in watches.iter().enumerate() {
            for &item in &group.items {
                let sel = Some(item);
                let all = tui.rows_around(&watches, day, sel, (80, 10_000), s);
                let some = tui.rows_around(&watches, day, sel, (80, h), s);
                let at = |rows: &[(Line, Option<Item>)]| {
                    let first = rows.iter().position(|(_, i)| *i == sel).unwrap();
                    (first, rows.iter().rposition(|(_, i)| *i == sel).unwrap())
                };
                let ((first, last), (from, to)) = (at(&all), at(&some));
                let cut = first - from;
                assert_eq!(text(&some), text(&all)[cut..cut + some.len()]);
                assert!(cut == 0 || from > h, "all before it that can be in sight");
                let below = some.len() - 1 - to;
                assert!(below > h || last + below + 1 == all.len(), "and after it");
            }
        }
    }
}
