//! Drawing. Three colours: the background, ink (and ink dimmed toward the background), and the red
//! thread, which on work screens means "act now": a petition, a failure, a broken thread, a
//! correction. States read as block density: █ active · ▒ review or waiting · ░ done · ✗ failed,
//! and a settled concept carries no mark. Reverse video is the cursor and nothing else; what is
//! chosen but not under the cursor sits on the surface colour.

mod acts;
mod chat;
mod first_goal;
mod markdown;
mod models;
mod proposals;
mod question;
mod sheet;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use theseus_canon::Concept;
use theseus_ledger::{Origin, PetitionId, Ref, Status, TaskStatus};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{
    self, Choice, DeckKey, Fresh, Prompt, Speaker, Tui, VIEWS, View, WorldKey, world_key,
};
use crate::art::{self, Ink};
use crate::entry::TAB;
use crate::model::{self, Item, Node, ThreadRow, WorldRow};
use crate::reader::{self, Cite, Exec, Health, Signer, Task, Watch};
use crate::why::{self, Mark};

#[derive(Clone, Copy)]
struct Sty {
    base: Style,
    dim: Style,
    red: Style,
    /// The cursor: the one row the keys act on.
    sel: Style,
    /// Chosen but not the cursor: the active tab, the watch on show, a row while something is
    /// being typed. A patch, so the text keeps its own colour.
    chosen: Style,
    bold: Style,
    /// The header flag while a petition is new.
    flash: Style,
    thread: Color,
}

impl Sty {
    fn new(ink: Ink) -> Sty {
        let base = Style::new().fg(ink.ink).bg(ink.bg);
        Sty {
            base,
            dim: base.fg(ink.dim),
            red: base.fg(ink.thread),
            sel: Style::new().fg(ink.bg).bg(ink.ink),
            chosen: Style::new().bg(ink.surface).add_modifier(Modifier::BOLD),
            bold: base.add_modifier(Modifier::BOLD),
            flash: Style::new()
                .fg(ink.bg)
                .bg(ink.thread)
                .add_modifier(Modifier::BOLD),
            thread: ink.thread,
        }
    }
}

/// A line, and whether it carries the mark (the cursor, or the chosen row).
type Row = (Line<'static>, bool);

fn span(text: impl Into<String>, style: Style) -> Span<'static> {
    Span::styled(text.into(), style)
}

fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// `text` cut to `max` columns, with `…` when cut.
fn fit(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut w = 0;
    for ch in text.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        out.push(ch);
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
    for ch in line.chars() {
        if ch == '\t' {
            let n = TAB - w % TAB;
            out.extend(std::iter::repeat_n(' ', n));
            w += n;
        } else {
            out.push(ch);
            w += ch.width().unwrap_or(0);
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
            for ch in word.chars() {
                let cw = ch.width().unwrap_or(0);
                if w + cw > max {
                    lines.push(line.trim_end().to_owned());
                    line.clear();
                    w = 0;
                }
                line.push(ch);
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

/// Draws `rows` into `area`, scrolled so the marked rows show. Marked rows take `mark`, and a
/// red glyph keeps its red under it.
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
        top = (end + 1).saturating_sub(h).min(at);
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
                if let Some(c) = buf.cell_mut((x, y)) {
                    let red = c.fg == s.thread;
                    c.set_style(mark);
                    if red {
                        c.fg = s.thread;
                    }
                }
            }
        }
    }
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

fn task_glyph(st: TaskStatus) -> &'static str {
    match st {
        TaskStatus::Active => "█",
        TaskStatus::Proposed | TaskStatus::Partial | TaskStatus::Blocked => "▒",
        TaskStatus::Done => "░",
        TaskStatus::Failed => "✗",
    }
}

fn exec_glyph(st: Status) -> &'static str {
    match st {
        Status::Running => "█",
        Status::Parked => "▒",
        Status::Done => "░",
        Status::Failed | Status::Diverged => "✗",
    }
}

/// `role (model)` → `role · model`, the way the logbook signs.
fn signature(signer: &Signer) -> String {
    match signer {
        Signer::Captain => "— Captain".into(),
        Signer::Crew(s) => match s.strip_suffix(')').and_then(|s| s.split_once(" (")) {
            Some((role, model)) => format!("— watch {role} · {model}"),
            None => format!("— watch {s}"),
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
        if area.height < 12 || area.width < 40 {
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
        let footer = Rect {
            y: area.y + area.height - 1,
            height: 1,
            ..area
        };
        let cursor = if self.connect.is_open() {
            self.models(buf, area, s)
        } else if self.at_home() {
            self.home(buf, area, s)
        } else {
            let bh = self.box_height(area);
            let header = Rect { height: 3, ..area };
            let body = Rect {
                y: area.y + 4,
                height: area.height - 5 - bh,
                ..area
            };
            self.header(buf, header, s);
            rule(buf, area, area.y + 3, s.dim);
            match self.view {
                View::Chat => {}
                _ if self.sheet().is_some() => self.sheet_view(buf, body, s),
                View::World => self.world_view(buf, body, s),
                View::Thread => self.thread_view(buf, body, s),
                View::Deck => self.deck_view(buf, body, s),
                View::Log => self.log_view(buf, body, s),
            }
            if self.view == View::Chat {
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
        self.footer(buf, footer, s);
        f.set_cursor_position(cursor);
    }

    /// The cursor's look: reversed while the keys move it, chosen while something is being typed.
    fn cursor(&self, s: Sty) -> Style {
        if !self.typing() { s.sel } else { s.chosen }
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
            // on the opening screen there is nothing to miss yet
            Health::Missing if self.at_home() => {}
            Health::Missing => out.push(span(
                "no ledger yet · it appears after the first run   ",
                s.dim,
            )),
            Health::Error(e) => out.push(span(format!("ledger error: {e}   "), s.red)),
        }
        if let Some(e) = &self.world_error {
            out.push(span(format!("canon error: {e}"), s.red));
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

    /// The world, the work in hand (or what is wrong with the records), what runs and what
    /// needs you; the views; today's spend. The oars move only while a crew rows.
    fn header(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let text = Rect {
            x: area.x + 1,
            width: area.width - 2,
            ..area
        };
        let tw = usize::from(text.width);
        let mut state = Vec::new();
        let running = self.snap.execs.iter().filter(|e| self.live(e)).count();
        if running > 0 {
            state.push(span(format!("{} {running} running", self.oars()), s.dim));
        }
        let open = self.needs_you();
        if open > 0 {
            let asked = self.snap.open_petitions().map(|p| Fresh::Petition(p.id));
            let proposed = self.snap.proposals.iter().map(|p| Fresh::Proposal(p.id));
            let new = asked.chain(proposed).any(|f| self.mark(f).is_some());
            if running > 0 {
                state.push(span("   ", s.base));
            }
            state.push(span(
                format!("⚑ {open} {}", needs(open)),
                if new { s.flash } else { s.red },
            ));
        }
        let state = Line::from(state);
        let left = tw.saturating_sub(state.width() + 2);
        let mut top = vec![span(self.world_title(), s.bold), span("   ", s.base)];
        let room = left.saturating_sub(top.iter().map(|sp| width(&sp.content)).sum());
        match self.trouble(s) {
            Some(wrong) => top.extend(wrong.spans),
            None if room > 0 => top.extend(self.breadcrumb(s, room).spans),
            None => {}
        }
        put(buf, text, 0, &clip(top, left));
        let sw = state.width() as u16;
        buf.set_line(text.x + text.width.saturating_sub(sw), text.y, &state, sw);

        let mut tabs = Vec::new();
        for (v, name) in VIEWS {
            let style = if v == self.view {
                s.base.patch(s.chosen)
            } else {
                s.dim
            };
            let new = v == View::Chat && self.unread;
            let name = if new {
                " Chat • ".to_owned()
            } else {
                format!(" {name} ")
            };
            tabs.push(span(name, style));
            tabs.push(span(" ", s.base));
        }
        put(buf, Rect { x: area.x, ..text }, 1, &Line::from(tabs));
        if let Some(today) = &self.snap.today {
            put(buf, text, 2, &budget_line(today, tw, s));
        }
    }

    /// The work in hand, from the goal down to the Task: the latest active Task and the goals
    /// its thread climbs through (the Vision is the world itself). Cut from the left, so the
    /// Task always shows.
    fn breadcrumb(&self, s: Sty, max: usize) -> Line<'static> {
        let Some(task) = self
            .snap
            .tasks
            .iter()
            .rev()
            .find(|t| t.status == TaskStatus::Active)
        else {
            return Line::from(span("No Task in progress", s.dim));
        };
        let mut crumbs: Vec<String> = Vec::new();
        if let Some(c) = self.bundle.read(&task.serves) {
            let up: Vec<&Concept> = self.bundle.why(c.id.as_str()).map_or_else(Vec::new, |w| {
                w.hops
                    .iter()
                    .filter_map(|h| self.bundle.read(h.to.as_str()))
                    .collect()
            });
            crumbs = std::iter::once(c)
                .chain(up)
                .filter(|c| !c.is_vision())
                .map(|c| why::title(c).to_owned())
                .collect();
            crumbs.reverse();
        }
        let sep = " › ";
        let total = |from: usize| {
            let cut = if from > 0 {
                width("…") + width(sep)
            } else {
                0
            };
            crumbs[from..]
                .iter()
                .map(|c| width(c) + width(sep))
                .sum::<usize>()
                + width(&task.title)
                + cut
        };
        let mut from = 0;
        while from < crumbs.len() && total(from) > max {
            from += 1;
        }
        let mut spans = Vec::new();
        if from > 0 {
            spans.push(span("…", s.dim));
            spans.push(span(sep, s.dim));
        }
        for c in &crumbs[from..] {
            spans.push(span(c.clone(), s.base));
            spans.push(span(sep, s.dim));
        }
        spans.push(span(task.title.clone(), s.bold));
        clip(spans, max)
    }

    // ── World ───────────────────────────────────────────────────────────────────

    fn world_view(&self, buf: &mut Buffer, area: Rect, s: Sty) {
        let lw = 36.min(area.width * 2 / 5);
        let left = Rect { width: lw, ..area };
        let right = Rect {
            x: area.x + lw + 3,
            width: area.width.saturating_sub(lw + 4),
            ..area
        };
        divider(buf, area, area.x + lw + 1, s);
        let rows = self.world_rows();
        let at = self.world_index(&rows);
        let w = usize::from(lw);
        let lines: Vec<Row> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let line = match r {
                    WorldRow::Group { ty, count, open } => Line::from(vec![
                        span(if *open { "▾ " } else { "▸ " }, s.dim),
                        span(fit(ty, w.saturating_sub(8)), s.bold),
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
            self.cursor(s)
        };
        list(buf, left, &lines, mark, s);
        match rows.get(at).map(world_key) {
            Some(WorldKey::Concept(id)) => self.concept_detail(buf, right, &id, s),
            Some(WorldKey::Group(ty)) => {
                let mut out: Vec<Row> = vec![
                    (Line::from(span(ty.clone(), s.bold)), false),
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
            None => put(
                buf,
                right,
                0,
                &Line::from(span("This World is empty", s.dim)),
            ),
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
            out.extend(plain(
                wrap(d, w)
                    .into_iter()
                    .map(|l| Line::from(span(l, s.base)))
                    .collect(),
            ));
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
            out.push((Line::from(span("Thread", s.dim)), false));
            out.extend(plain(why_rows(&why::concept(&self.bundle, id), "  ", w, s)));
        }
        let text = sheet::concept_text(c, w, s);
        if !text.is_empty() {
            out.push((Line::default(), false));
            out.push((Line::from(span("Text · PgDn reads it", s.dim)), false));
            out.extend(plain(text));
        }
        list(buf, area, &out, self.cursor(s), s);
    }

    // ── Thread ──────────────────────────────────────────────────────────────────

    fn thread_view(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let lw = 44.min(area.width / 2);
        let left = Rect { width: lw, ..area };
        let right = Rect {
            x: area.x + lw + 3,
            width: area.width.saturating_sub(lw + 4),
            ..area
        };
        divider(buf, area, area.x + lw + 1, s);
        let rows = model::thread_rows(&self.bundle, &self.snap);
        if rows.is_empty() {
            put(
                buf,
                left,
                0,
                &Line::from(span("This World has no Vision and no Goal", s.dim)),
            );
            return;
        }
        let at = rows
            .iter()
            .position(|r| Some(&r.node) == self.thread.as_ref())
            .unwrap_or(0);
        let w = usize::from(lw);
        let lines: Vec<Row> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let mut spans = vec![span(r.prefix.clone(), s.dim)];
                let room = w.saturating_sub(width(&r.prefix) + 10);
                match &r.node {
                    Node::Goal(id) => {
                        let c = self.bundle.read(id);
                        let kind = c.map_or_else(|| "Goal".into(), why::kind);
                        let glyph = match kind.as_str() {
                            "Vision" => "◆",
                            "Epoch" => "◇",
                            _ => "○",
                        };
                        spans.push(span(format!("{glyph} {kind} "), s.dim));
                        spans.push(span(fit(c.map_or(id.as_str(), why::title), room), s.bold));
                    }
                    Node::Task(id) => match self.snap.task(*id) {
                        Some(t) => {
                            let gs = if t.status == TaskStatus::Failed {
                                s.red
                            } else {
                                s.base
                            };
                            spans.push(span(format!("{} ", task_glyph(t.status)), gs));
                            spans.push(span(fit(&t.title, room), s.base));
                            if let Some(via) = &r.via {
                                spans.push(span(format!(" · via {}", fit(via, 18)), s.dim));
                            }
                        }
                        None => spans.push(span(id.to_string(), s.dim)),
                    },
                    Node::Broken => spans.push(span("✗ thread breaks before the Vision", s.red)),
                }
                (Line::from(spans), i == at)
            })
            .collect();
        list(buf, left, &lines, self.cursor(s), s);
        let rw = usize::from(right.width);
        let out: Vec<Line> = match &rows[at].node {
            Node::Goal(id) => self.goal_detail(id, &rows, at, rw, s),
            Node::Task(id) => self.task_detail(*id, rw, s),
            Node::Broken => vec![
                Line::from(span("Broken thread", s.red)),
                Line::default(),
                Line::from(span(
                    "The work and goals below never reach the Vision, however far up the Canon they go.",
                    s.base,
                )),
                Line::from(span("Pick one to see where its thread stops.", s.dim)),
            ],
        };
        reading(buf, right, out, s);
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
            Line::from(span(why::title(c).to_owned(), s.bold)),
            Line::from(span(
                format!("{} · {}", why::kind(c), concept_status(c)),
                s.dim,
            )),
            Line::from(span(c.id.to_string(), s.dim)),
        ];
        if let Some(d) = &c.description {
            out.push(Line::default());
            out.extend(wrap(d, w).into_iter().map(|l| Line::from(span(l, s.base))));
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
            out.push(Line::from(span("No Tasks under this goal yet", s.dim)));
        } else {
            out.push(Line::from(span(format!("Tasks {}", under.len()), s.dim)));
        }
        for t in under {
            out.push(Line::from(vec![
                span(format!("  {} ", task_glyph(t.status)), s.base),
                span(t.title.clone(), s.base),
                span(format!(" · {}", t.id), s.dim),
            ]));
        }
        if !c.is_vision() {
            out.push(Line::default());
            out.push(Line::from(span("Thread", s.dim)));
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
        let mut out = vec![
            Line::from(span(t.title.clone(), s.bold)),
            Line::from(span(format!("{} · serves {serves}", t.status), s.dim)),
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
        let execs: Vec<_> = self
            .snap
            .execs
            .iter()
            .filter(|e| self.snap.exec_task.get(&e.id) == Some(&id))
            .collect();
        if execs.is_empty() {
            out.push(Line::from(span("No executions yet", s.dim)));
        } else {
            out.push(Line::from(span(
                format!("Executions {}", execs.len()),
                s.dim,
            )));
        }
        for e in execs.iter().take(8) {
            out.push(Line::from(vec![
                span(format!("  {} ", exec_glyph(e.status)), s.base),
                span(format!("{} · {} · {}", e.id, self.state(e), e.role), s.base),
            ]));
        }
        out
    }

    // ── Deck ────────────────────────────────────────────────────────────────────

    /// An execution's state in words: "needs you" when it is parked on an open petition.
    fn state(&self, e: &Exec) -> String {
        match e.status {
            Status::Parked if self.snap.asks(e.id).is_some() => "needs you".into(),
            st => st.to_string(),
        }
    }

    /// What needs you first, each petition a card: the whole question, then the keys that
    /// answer it. Then the executions, each led by its work.
    fn deck_view(&self, buf: &mut Buffer, area: Rect, s: Sty) {
        let keys = self.deck_rows();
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
        .min(area.width);
        let left = Rect { width: lw, ..area };
        let right = Rect {
            x: area.x + lw + 3,
            width: area.width.saturating_sub(lw + 4),
            ..area
        };
        divider(buf, area, area.x + lw + 1, s);
        let w = usize::from(lw);
        let mut rows: Vec<Row> = Vec::new();
        let open: Vec<_> = self.snap.open_petitions().collect();
        let receipts: Vec<_> = self
            .answered
            .iter()
            .filter_map(|id| {
                self.snap
                    .petitions
                    .iter()
                    .find(|p| p.id == *id && p.answer.is_some())
            })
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
            let mut question = wrap(&p.question, w.saturating_sub(3));
            // on a small screen the choices stay in sight, and the end of a long question gives way
            let room = usize::from(area.height)
                .saturating_sub(choices.len())
                .max(1);
            if here && question.len() > room {
                question.truncate(room);
                if let Some(last) = question.last_mut() {
                    *last = format!("{} … F1 shows all", fit(last, w.saturating_sub(18)));
                }
            }
            for (k, text) in question.into_iter().enumerate() {
                let mut line = if k == 0 {
                    vec![span(gutter.clone(), s.base), span("⚑ ", s.red)]
                } else {
                    vec![span("   ", s.base)]
                };
                line.push(span(text, s.base));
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
        if self.snap.execs.is_empty() {
            rows.push((
                Line::from(span(
                    "No executions yet · they appear when the crew sets sail",
                    s.dim,
                )),
                false,
            ));
        } else {
            rows.push((self.exec_summary(w, s), false));
        }
        let slots = Slots::new(self, w);
        for e in &self.snap.execs {
            let here = sel == Some(DeckKey::Exec(e.id));
            rows.extend(
                self.exec_row(e, w, &slots, s)
                    .into_iter()
                    .map(|l| (l, here)),
            );
        }
        list_with(buf, left, &rows, below, self.cursor(s), s);
        let rw = usize::from(right.width);
        let out = match sel {
            Some(DeckKey::Petition(p)) => self.petition_pane(p, rw, s),
            Some(DeckKey::Proposal(p)) => return self.proposal_pane(buf, right, p, s),
            Some(DeckKey::Exec(e)) => why_rows(
                &why::chain(self.reader.conn(), &self.bundle, &Cite::Ref(Ref::Exec(e))),
                "",
                rw,
                s,
            ),
            None => Vec::new(),
        };
        reading(buf, right, out, s);
    }

    /// `Executions 4   1 needs you · 1 failed · 2 done`: no zeros, and what needs you first, so
    /// a narrow pane drops the done before the failed.
    fn exec_summary(&self, w: usize, s: Sty) -> Line<'static> {
        let execs = &self.snap.execs;
        let count = |f: &dyn Fn(&Exec) -> bool| execs.iter().filter(|e| f(e)).count();
        let waiting = |e: &Exec| e.status == Status::Parked && self.snap.asks(e.id).is_some();
        let waits = count(&waiting);
        let counts = [
            (waits, needs(waits)),
            (count(&|e| self.live(e)), "running"),
            (count(&|e| self.cut_off(e)), "cut off"),
            (
                count(&|e| e.status == Status::Parked && !waiting(e)),
                "parked",
            ),
            (
                count(&|e| {
                    !self.was_stopped(e) && matches!(e.status, Status::Failed | Status::Diverged)
                }),
                "failed",
            ),
            (count(&|e| self.was_stopped(e)), "stopped"),
            (count(&|e| e.status == Status::Done), "done"),
        ];
        let more = if execs.len() == reader::EXEC_LIMIT {
            "+"
        } else {
            ""
        };
        let head = format!("{}{more}", execs.len());
        let mut tail = String::new();
        for (n, what) in counts.iter().filter(|(n, _)| *n > 0) {
            let part = format!("{}{n} {what}", if tail.is_empty() { "   " } else { " · " });
            if width("Executions ") + width(&head) + width(&tail) + width(&part) > w {
                break;
            }
            tail.push_str(&part);
        }
        Line::from(vec![
            span("Executions ", s.bold),
            span(head, s.dim),
            span(tail, s.dim),
        ])
    }

    /// `▒ Triage issues · needs you      navigator    12m  exec/4`: the work, then what holds
    /// it, then crew, time and id in fixed slots on the right. A failure's cause that does not
    /// fit beside the work gets a line of its own.
    fn exec_row(&self, e: &Exec, w: usize, slots: &Slots, s: Sty) -> Vec<Line<'static>> {
        let gutter = self
            .mark(Fresh::Exec(e.id))
            .map_or_else(|| " ".to_owned(), String::from);
        let stopped = self.was_stopped(e);
        let failed = !stopped && matches!(e.status, Status::Failed | Status::Diverged);
        let task = self
            .snap
            .exec_task
            .get(&e.id)
            .and_then(|t| self.snap.task(*t));
        let dream = if e.origin == Origin::Dream {
            "☾ "
        } else {
            ""
        };
        let (title, ts) = match task {
            Some(t) => (format!("{dream}{}", t.title), s.base),
            None => (format!("{dream}outside a run"), s.dim),
        };
        let note = match e.status {
            Status::Parked => Some(self.state(e)),
            Status::Failed if stopped => Some("stopped".into()),
            Status::Failed => Some(e.cause().unwrap_or_else(|| "failed".into())),
            Status::Diverged => Some("diverged from its journal".into()),
            Status::Running if self.stopping(e) => Some("stopping…".into()),
            Status::Running if self.cut_off(e) => Some("cut off".into()),
            Status::Running | Status::Done => None,
        };
        let flex = w.saturating_sub(slots.fixed());
        let title = fit(&title, flex);
        let mut used = width(&title);
        let mut spans = vec![
            span(gutter, s.base),
            span(
                match self.cut_off(e) {
                    true => "▒ ".to_owned(),
                    false if stopped => "░ ".to_owned(),
                    false => format!("{} ", exec_glyph(e.status)),
                },
                if failed { s.red } else { s.base },
            ),
            span(title, ts),
        ];
        let mut cause = None;
        match note {
            Some(note) if flex >= used + 3 + width(&note) => {
                used += 3 + width(&note);
                spans.push(span(" · ", s.dim));
                spans.push(span(note, s.dim));
            }
            Some(note) if failed => cause = Some(note),
            _ => {}
        }
        spans.push(span(" ".repeat(flex.saturating_sub(used)), s.base));
        spans.push(span(format!("  {}", cell(&e.role, slots.role)), s.dim));
        let time = self.when(e);
        let ts = if self.live(e) { s.base } else { s.dim };
        spans.push(span(format!(" {time:>0$}", slots.time), ts));
        if slots.id > 0 {
            spans.push(span(format!("  {:>1$}", e.id.to_string(), slots.id), s.dim));
        }
        let mut lines = vec![Line::from(spans)];
        if let Some(cause) = cause {
            lines.push(Line::from(vec![
                span("   ", s.base),
                span(fit(&cause, w.saturating_sub(3)), s.dim),
            ]));
        }
        lines
    }

    /// Elapsed while it lives (`quiet` once its journal has been silent a while), the clock it
    /// ended at once it is over.
    fn when(&self, e: &Exec) -> String {
        if let Some(q) = self.quiet(e) {
            return format!("quiet {}", elapsed(q));
        }
        match e.status {
            Status::Running if self.cut_off(e) => why::clock(&e.started_at).to_owned(),
            Status::Running | Status::Parked => e
                .started
                .map_or_else(String::new, |t| elapsed(app::now() - t)),
            _ => why::clock(e.ended_at.as_deref().unwrap_or(&e.started_at)).to_owned(),
        }
    }

    /// Who asked and for what; the why chain folded behind Enter.
    fn petition_pane(&self, id: PetitionId, w: usize, s: Sty) -> Vec<Line<'static>> {
        let Some(p) = self.snap.petitions.iter().find(|p| p.id == id) else {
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
            wrap(
                &format!(
                    "It waits until you answer · {id} · {}#{}",
                    p.execution, p.seq
                ),
                w,
            )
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
        divider(buf, area, area.x + lw + 1, s);
        let watches = self.watches();
        let Some(wi) = self.watch_index(&watches) else {
            let said = match &self.git.error {
                Some(e) => format!("What changed in the World cannot be read: {e}"),
                None if self.git.first() => "Reading what changed in the World…".into(),
                None => "The log is empty. What Theseus does, and why, is written here.".into(),
            };
            put(buf, right, 0, &Line::from(span(said, s.dim)));
            return;
        };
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
        if let Some(e) = &self.git.error {
            title.push_str(&format!(" · changes of the World cannot be read: {e}"));
        } else if wi == 0 && self.git.more {
            title.push_str(" · older changes of the World are not shown");
        }
        let title = Line::from(span(title, s.dim));
        let mut rows: Vec<(Line<'static>, Option<Item>)> = vec![(ellipsize(&title, w), None)];
        let cursor = self.cursor(s);
        for &item in &group.items {
            let selected = sel == Some(item);
            let i = match item {
                Item::Entry(i) => i,
                Item::Change(k) => {
                    let at = selected.then_some(cursor);
                    let change = sheet::change_rows(&self.git.changes[k], at, w, s);
                    rows.extend(change.into_iter().map(|l| (l, Some(item))));
                    continue;
                }
            };
            let e = &self.snap.log[i];
            let captain = e.signer == Signer::Captain;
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
                    .map_or_else(|| of.to_string(), |o| o.time().to_owned());
                lead.push(span("correction ", s.red.add_modifier(Modifier::BOLD)));
                lead.push(span(format!("↑{when} — "), s.dim));
            }
            let lead_w: usize = lead.iter().map(|sp| width(&sp.content)).sum();
            let room = w.saturating_sub(8);
            let mut text_lines = wrap(&format!("{}{}", " ".repeat(lead_w), e.text), room);
            // the forward link to the correction goes on the last line, or on a line of its own
            let link = struck.map(|by| {
                let ids: Vec<String> = by.iter().map(ToString::to_string).collect();
                format!("  → correction {}", ids.join(", "))
            });
            if let (Some(link), Some(last)) = (&link, text_lines.last())
                && width(last) + width(link) > room
            {
                text_lines.push(String::new());
            }
            if let Some(first) = text_lines.first_mut() {
                *first = first.chars().skip(lead_w).collect();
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
                spans.push(span(t, text_style));
                if k + 1 == n
                    && let Some(link) = &link
                {
                    spans.push(span(link.clone(), s.red));
                }
                rows.push((Line::from(spans), Some(item)));
            }
            // citations, then who signed it, beside them
            let mut cites = vec![bar.clone(), span("       ", s.base)];
            for (k, c) in e.cites.iter().enumerate() {
                let open = self.log.open == Some((e.id, k));
                let mut style = if open {
                    s.base.add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
                } else {
                    s.dim
                };
                if selected && k == self.log.cite.min(e.cites.len() - 1) {
                    style = style.patch(cursor);
                }
                let text = if open {
                    format!("[{c} ▾]")
                } else {
                    format!("[{c}]")
                };
                cites.push(span(text, style));
                cites.push(span(" ", s.base));
            }
            let sig = signature(&e.signer);
            let used: usize = cites.iter().map(|sp| width(&sp.content)).sum();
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
        if first < top {
            top = first;
        }
        if last >= top + h {
            top = first.min(last + 1 - h);
        }
        self.log.scroll = top;
        for (k, (line, _)) in rows.iter().skip(top).take(h).enumerate() {
            buf.set_line(right.x, right.y + k as u16, line, right.width);
        }
        // what arrived is seen once it is on screen; what landed below says so
        let shown: Vec<Item> = rows.iter().skip(top).take(h).filter_map(|r| r.1).collect();
        for item in &shown {
            if let Item::Entry(i) = item {
                self.log.unseen.remove(&self.snap.log[*i].id);
            }
        }
        let below = shown.last().map_or(0, |last| {
            let after = group.items.iter().skip_while(|i| *i != last);
            after
                .filter(|i| {
                    matches!(i, Item::Entry(i) if self.log.unseen.contains(&self.snap.log[*i].id))
                })
                .count()
        });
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
    fn keys(&self) -> Vec<(String, String)> {
        if self.connect.is_open() {
            return self.models_keys();
        }
        let esc = match self.console.prompt {
            Prompt::Say => "clear",
            _ => "set aside",
        };
        if !self.commands().is_empty() {
            return pairs(&[("↑↓", "choose"), ("Enter", "run"), ("Esc", esc)]);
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
                    ("Enter", "reject · it is final"),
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
            View::Chat if self.at_home() => {
                pairs(&[("Enter", "send"), ("↑↓", "examples"), ("/", "commands")])
            }
            View::Chat if !self.goal_choices().is_empty() => {
                pairs(&[("↑↓", "choose"), ("Enter", "pick"), ("/", "commands")])
            }
            View::Chat => {
                let mut out = match self.chat.pick {
                    Some(Choice::Reply(..) | Choice::Send) => pairs(&[
                        ("←→", "choose"),
                        ("Enter", "answer · it is final"),
                        ("Esc", "leave it"),
                    ]),
                    Some(_) => pairs(&[("←→", "choose"), ("Enter", "do it"), ("Esc", "leave it")]),
                    None if self.speaking.is_some() => pairs(&[("Esc", "stop"), ("/", "commands")]),
                    None => pairs(&[("Enter", "send"), ("/", "commands")]),
                };
                if self.chat.pick.is_none() && !self.choices().is_empty() {
                    out.extend(pairs(&[("←→", "choose")]));
                }
                if self.chat.rows > self.chat.height {
                    out.extend(pairs(&[("↑↓", "scroll")]));
                }
                out
            }
            View::World => {
                let rows = self.world_rows();
                let mut out = if self.world.rel.is_some() {
                    pairs(&[
                        ("↑↓", "relation"),
                        ("Enter", "go there"),
                        ("PgDn", "read"),
                        ("←", "list"),
                    ])
                } else {
                    let mut out = pairs(&[("↑↓", "move")]);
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
                    Some(DeckKey::Petition(p)) => {
                        let enter = match self.deck_choices(p).get(self.answer) {
                            Some((Choice::Why(_), _)) => "why",
                            Some((Choice::Reply(..), _)) => "answer · it is final",
                            _ => "write",
                        };
                        pairs(&[("↑↓", "move"), ("←→", "answer"), ("Enter", enter)])
                    }
                    Some(DeckKey::Proposal(p)) => self.proposal_keys(p),
                    Some(DeckKey::Exec(id)) => {
                        let mut out = pairs(&[("↑↓", "move")]);
                        let e = self.snap.execs.iter().find(|e| e.id == id);
                        if e.is_some_and(|e| {
                            (self.live(e) || e.status == Status::Parked) && !self.stopping(e)
                        }) {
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
                let mut out = pairs(&[("↑↓", "entry")]);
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

    fn footer(&self, buf: &mut Buffer, area: Rect, s: Sty) {
        let w = usize::from(area.width);
        if let Some((text, red)) = &self.notice {
            let style = if *red { s.red } else { s.base };
            put(buf, area, 0, &Line::from(span(fit(text, w), style)));
            return;
        }
        let left = keys_line(&self.keys(), s);
        let views = if self.connect.is_open() {
            "F1-F5"
        } else {
            "Tab"
        };
        let right = keys_line(&pairs(&[(views, "views"), ("Ctrl+C", "quit")]), s);
        let lw: usize = left.iter().map(|sp| width(&sp.content)).sum();
        let rw: usize = right.iter().map(|sp| width(&sp.content)).sum();
        if lw + rw + 2 <= w {
            put(buf, area, 0, &Line::from(left));
            let x = area.x + (w - rw) as u16;
            buf.set_line(x, area.y, &Line::from(right), rw as u16);
        } else {
            put(buf, area, 0, &clip(left, w));
        }
    }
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
/// cap, so the bar never moves, then the dreams' part; red only once the cap is reached. With no cap, the numbers and
/// the words `no daily cap`, and no bar.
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
        Some(v) => format!("verified {} {}", v.by, v.at.get(..10).unwrap_or(&v.at)),
        None => "unverified".into(),
    }
}

/// Widths of the right-hand slots of an execution row: crew role, time, id. The id is dropped
/// when the row is too narrow to spare it.
struct Slots {
    role: usize,
    time: usize,
    id: usize,
}

impl Slots {
    fn new(tui: &Tui, w: usize) -> Slots {
        let execs = &tui.snap.execs;
        let role = execs
            .iter()
            .map(|e| width(&e.role))
            .max()
            .unwrap_or(0)
            .min(12);
        let time = execs
            .iter()
            .map(|e| width(&tui.when(e)))
            .max()
            .unwrap_or(0)
            .max(5);
        let id = execs
            .iter()
            .map(|e| width(&e.id.to_string()))
            .max()
            .unwrap_or(0);
        let mut slots = Slots { role, time, id };
        if w.saturating_sub(slots.fixed()) < 20 {
            slots.id = 0;
        }
        slots
    }

    /// Columns taken by the gutter, glyph and slots; the rest is the work's.
    fn fixed(&self) -> usize {
        let id = if self.id > 0 { self.id + 2 } else { 0 };
        3 + self.role + 2 + 1 + self.time + id
    }
}
