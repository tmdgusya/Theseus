//! Drawing. Three colours: the background, ink (and ink dimmed toward the background), and the red
//! thread for the one thing that matters most: a petition, a broken thread, a correction, the
//! thread itself when a why chain unfolds. States read as block density: █ active · ▒ review ·
//! ░ done/idle.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use theseus_canon::Concept;
use theseus_ledger::{Origin, Status, TaskStatus};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{DeckKey, Focus, Prompt, Speaker, Tui, VIEWS, View, WorldKey, world_key};
use crate::art::{self, Ink};
use crate::model::{self, Node, WorldRow};
use crate::reader::{self, Cite, Health, Signer, Watch};
use crate::why::{self, Mark};

#[derive(Clone, Copy)]
struct Sty {
    base: Style,
    dim: Style,
    red: Style,
    sel: Style,
    bold: Style,
}

impl Sty {
    fn new(ink: Ink) -> Sty {
        let base = Style::new().fg(ink.ink).bg(ink.bg);
        Sty {
            base,
            dim: base.fg(ink.dim),
            red: base.fg(ink.thread),
            sel: Style::new().fg(ink.bg).bg(ink.ink),
            bold: base.add_modifier(Modifier::BOLD),
        }
    }
}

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

/// Greedy wrap by columns, breaking at spaces when it can and anywhere when it must.
fn wrap(text: &str, max: usize) -> Vec<String> {
    let max = max.max(4);
    let mut lines = Vec::new();
    for para in text.split('\n') {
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

fn put(buf: &mut Buffer, area: Rect, dy: u16, line: &Line) {
    if dy < area.height {
        buf.set_line(area.x, area.y + dy, line, area.width);
    }
}

fn rule(buf: &mut Buffer, area: Rect, y: u16, style: Style) {
    buf.set_string(area.x, y, "─".repeat(usize::from(area.width)), style);
}

/// Draws `rows` into `area`, scrolled so the selected row shows; the selected row is reversed.
fn list(buf: &mut Buffer, area: Rect, rows: &[Row], s: Sty) {
    list_marked(buf, area, rows, s.sel);
}

/// [`list`], with the selected row in `mark`.
fn list_marked(buf: &mut Buffer, area: Rect, rows: &[Row], mark: Style) {
    let h = usize::from(area.height);
    let at = rows.iter().position(|(_, sel)| *sel).unwrap_or(0);
    let top = at.saturating_sub(h.saturating_sub(1).min(h * 2 / 3));
    for (i, (line, sel)) in rows.iter().skip(top).take(h).enumerate() {
        let y = area.y + i as u16;
        buf.set_line(area.x, y, line, area.width);
        if *sel {
            buf.set_style(
                Rect {
                    y,
                    height: 1,
                    ..area
                },
                mark,
            );
        }
    }
}

fn status_glyph(c: &Concept) -> &'static str {
    match c.status {
        Some(theseus_canon::Status::Stable) => "█",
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

/// Why lines, wrapped to `max` columns, each led by `lead`.
fn why_rows(lines: &[why::Line], lead: &str, max: usize, s: Sty) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for l in lines {
        let pad = "  ".repeat(usize::from(l.depth));
        let (glyph, gstyle, tstyle) = match l.mark {
            Mark::Head => ("", s.base, s.base),
            Mark::Field => ("", s.base, s.base),
            Mark::Hop => ("◀ ", s.red, s.base),
            Mark::Task => ("◀ ", s.red, s.bold),
            Mark::Vision => ("◀ ", s.red, s.bold),
            Mark::Broken => ("✗ ", s.red, s.red),
        };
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
        let area = f.area();
        let ink = self.ink();
        let s = Sty::new(ink);
        if self.splash {
            if art::splash(f.buffer_mut(), area, self.renderer, self.t(), ink).is_some() {
                return;
            }
            self.splash = false;
        }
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
        // The emblem needs six rows to read as a moon and a sail; small terminals get four.
        let hh = if area.height >= 30 { 6 } else { 4 };
        let header = Rect { height: hh, ..area };
        let body = Rect {
            y: area.y + hh + 1,
            height: area.height - hh - 6,
            ..area
        };
        let console = Rect {
            y: area.y + area.height - 4,
            height: 3,
            ..area
        };
        let footer = Rect {
            y: area.y + area.height - 1,
            height: 1,
            ..area
        };
        self.header(buf, header, s);
        rule(buf, area, area.y + hh, s.dim);
        match self.view {
            View::World => self.world_view(buf, body, s),
            View::Thread => self.thread_view(buf, body, s),
            View::Deck => self.deck_view(buf, body, s),
            View::Log => self.log_view(buf, body, s),
        }
        rule(buf, area, console.y - 1, s.dim);
        let cursor = self.console_view(buf, console, s);
        self.footer(buf, footer, s);
        if let Some(c) = cursor {
            f.set_cursor_position(c);
        }
    }

    fn world_title(&self) -> String {
        self.bundle
            .concepts()
            .find(|c| c.is_type("World"))
            .and_then(|c| c.title.clone())
            .unwrap_or_else(|| {
                self.bundle
                    .root()
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            })
    }

    fn header(&self, buf: &mut Buffer, area: Rect, s: Sty) {
        let ew = (area.height * 16 / 3).min(area.width / 4);
        art::emblem(buf, Rect { width: ew, ..area }, self.t(), self.ink());
        let pad = (area.height - 4) / 2;
        let text = Rect {
            x: area.x + ew + 2,
            y: area.y + pad,
            width: area.width.saturating_sub(ew + 2),
            height: 4,
        };
        let ledger = match &self.reader.health {
            Health::Ok => {
                let n = self.snap.execs.len();
                let more = if n == reader::EXEC_LIMIT { "+" } else { "" };
                span(format!("ledger · {n}{more} executions · live"), s.dim)
            }
            Health::Missing => span("ledger missing: the engine has not written it yet", s.red),
            Health::Error(e) => span(format!("ledger error: {e}"), s.red),
        };
        let mut top = vec![
            span("T H E S E U S", s.bold),
            span("   world ", s.dim),
            span(self.world_title(), s.base),
            span("   ", s.base),
            ledger,
        ];
        if let Some(e) = &self.world_error {
            top.push(span(format!("   canon error: {e}"), s.red));
        }
        put(buf, text, 0, &Line::from(top));
        let open = self.snap.open_petitions().count();
        let flag = match open {
            0 => span("⚑ 0", s.dim),
            1 => span("⚑ 1 petition", s.red),
            n => span(format!("⚑ {n} petitions"), s.red),
        };
        put(
            buf,
            text,
            1,
            &Line::from(vec![
                span("budget ", s.dim),
                span("░".repeat(16), s.dim),
                span(" unmetered", s.dim),
                span("    ", s.base),
                flag,
                span(format!("    {}", self.palette.name), s.dim),
            ]),
        );
        let mut tabs = Vec::new();
        for (i, (v, name)) in VIEWS.iter().enumerate() {
            let label = format!(" {} {name} ", i + 1);
            tabs.push(span(label, if *v == self.view { s.sel } else { s.base }));
            tabs.push(span(" ", s.base));
        }
        put(buf, text, 2, &Line::from(tabs));
        put(buf, text, 3, &self.position(s));
    }

    /// Position (the goal › the Task at hand) and heading (the goal above it), from the latest active Task.
    fn position(&self, s: Sty) -> Line<'static> {
        let Some(task) = self
            .snap
            .tasks
            .iter()
            .rev()
            .find(|t| t.status == TaskStatus::Active)
        else {
            return Line::from(vec![
                span("position ", s.dim),
                span("at anchor · no Task in progress", s.dim),
            ]);
        };
        let served = self.bundle.read(&task.serves);
        let mut spans = vec![span("position ", s.dim)];
        if let Some(c) = served {
            spans.push(span(
                format!("{} {} › ", why::kind(c), why::title(c)),
                s.base,
            ));
        }
        spans.push(span(format!("Task {}", task.title), s.base));
        let course = served.and_then(|c| {
            let w = self.bundle.why(c.id.as_str())?;
            let up = w
                .hops
                .first()
                .and_then(|h| self.bundle.read(h.to.as_str()))?;
            Some(format!("{} {}", why::kind(up), why::title(up)))
        });
        if let Some(course) = course {
            spans.push(span("   heading ", s.dim));
            spans.push(span(course, s.base));
        }
        Line::from(spans)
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
        for y in area.y..area.y + area.height {
            buf.set_string(area.x + lw + 1, y, "│", s.dim);
        }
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
                            span(fit(title, w.saturating_sub(4)), s.base),
                        ])
                    }
                };
                (line, i == at)
            })
            .collect();
        // In the relations, the concept they belong to stays marked, underlined.
        let mark = if self.world.rel.is_some() {
            s.bold.add_modifier(Modifier::UNDERLINED)
        } else {
            s.sel
        };
        list_marked(buf, left, &lines, mark);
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
                list(buf, right, &out, s);
            }
            None => put(
                buf,
                right,
                0,
                &Line::from(span("This World is empty", s.dim)),
            ),
        }
    }

    fn concept_detail(&self, buf: &mut Buffer, area: Rect, id: &str, s: Sty) {
        let Some(c) = self.bundle.read(id) else {
            return;
        };
        let w = usize::from(area.width);
        let mut out: Vec<Row> = vec![(Line::from(span(why::title(c).to_owned(), s.bold)), false)];
        let status = c
            .status
            .map_or("—".to_owned(), |st| format!("{st:?}").to_lowercase());
        let verified = match c.verified.last() {
            Some(v) => format!("verified {} {}", v.by, v.at.get(..10).unwrap_or(&v.at)),
            None => "unverified".into(),
        };
        out.push((
            Line::from(span(
                format!("{} · {status} · {verified}", why::kind(c)),
                s.dim,
            )),
            false,
        ));
        out.push((Line::from(span(c.id.to_string(), s.dim)), false));
        if let Some(d) = &c.description {
            out.push((Line::default(), false));
            out.extend(
                wrap(d, w)
                    .into_iter()
                    .map(|l| (Line::from(span(l, s.base)), false)),
            );
        }
        let rels = self.relations(id);
        out.push((Line::default(), false));
        out.push((
            Line::from(span(format!("relations {}", rels.len()), s.dim)),
            false,
        ));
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
        out.push((Line::default(), false));
        out.push((Line::from(span("Thread · up to the Vision", s.dim)), false));
        if c.is_vision() {
            out.push((
                Line::from(vec![
                    span("  ◆ ", s.red),
                    span("This is the Vision", s.bold),
                ]),
                false,
            ));
        }
        out.extend(
            why_rows(&why::concept(&self.bundle, id), "  ", w, s)
                .into_iter()
                .map(|l| (l, false)),
        );
        list(buf, area, &out, s);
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
        for y in area.y..area.y + area.height {
            buf.set_string(area.x + lw + 1, y, "│", s.dim);
        }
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
                    Node::Broken => {
                        spans.push(span("✗ broken thread · never reaches the Vision", s.red))
                    }
                }
                (Line::from(spans), i == at)
            })
            .collect();
        list(buf, left, &lines, s);
        let rw = usize::from(right.width);
        let out: Vec<Line> = match &rows[at].node {
            Node::Goal(id) => {
                let mut out = Vec::new();
                if let Some(c) = self.bundle.read(id) {
                    out.push(Line::from(span(why::title(c).to_owned(), s.bold)));
                    let st = c
                        .status
                        .map_or("—".to_owned(), |st| format!("{st:?}").to_lowercase());
                    out.push(Line::from(span(
                        format!("{} · {st} · {}", why::kind(c), c.id),
                        s.dim,
                    )));
                    if let Some(d) = &c.description {
                        out.push(Line::default());
                        out.extend(wrap(d, rw).into_iter().map(|l| Line::from(span(l, s.base))));
                    }
                    out.push(Line::default());
                    let serving: Vec<_> =
                        self.snap.tasks.iter().filter(|t| t.serves == *id).collect();
                    out.push(Line::from(span(
                        format!("Tasks serving this goal {}", serving.len()),
                        s.dim,
                    )));
                    for t in serving {
                        out.push(Line::from(vec![
                            span(format!("  {} ", task_glyph(t.status)), s.base),
                            span(format!("{} {}", t.id, t.title), s.base),
                        ]));
                    }
                    out.push(Line::default());
                    out.push(Line::from(span("Thread · up to the Vision", s.dim)));
                    if c.is_vision() {
                        out.push(Line::from(vec![
                            span("  ◆ ", s.red),
                            span("This is the Vision", s.bold),
                        ]));
                    }
                    out.extend(why_rows(&why::concept(&self.bundle, id), "  ", rw, s));
                }
                out
            }
            Node::Task(id) => {
                let id = *id;
                let mut out = Vec::new();
                if let Some(t) = self.snap.task(id) {
                    out.push(Line::from(span(t.title.clone(), s.bold)));
                    out.push(Line::from(span(
                        format!("{id} · {} · serves {}", t.status, t.serves),
                        s.dim,
                    )));
                    out.push(Line::default());
                    let execs: Vec<_> = self
                        .snap
                        .execs
                        .iter()
                        .filter(|e| self.snap.exec_task.get(&e.id) == Some(&id))
                        .collect();
                    out.push(Line::from(span(
                        format!("executions {}", execs.len()),
                        s.dim,
                    )));
                    for e in execs.iter().take(8) {
                        out.push(Line::from(vec![
                            span(format!("  {} ", exec_glyph(e.status)), s.base),
                            span(format!("{} · {} · {}", e.id, e.status, e.crew()), s.base),
                        ]));
                    }
                    out.push(Line::default());
                    out.push(Line::from(span("Thread · theseus why", s.dim)));
                    out.extend(why_rows(
                        &why::chain(self.reader.conn(), &self.bundle, &Cite::Task(id)),
                        "  ",
                        rw,
                        s,
                    ));
                }
                out
            }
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
        let rows: Vec<Row> = out.into_iter().map(|l| (l, false)).collect();
        list(buf, right, &rows, s);
    }

    // ── Deck ────────────────────────────────────────────────────────────────────

    fn deck_view(&self, buf: &mut Buffer, area: Rect, s: Sty) {
        let lw = (area.width * 11 / 20).max(40).min(area.width);
        let left = Rect {
            width: lw,
            height: area.height.saturating_sub(2),
            ..area
        };
        let right = Rect {
            x: area.x + lw + 3,
            width: area.width.saturating_sub(lw + 4),
            ..area
        };
        for y in area.y..area.y + area.height {
            buf.set_string(area.x + lw + 1, y, "│", s.dim);
        }
        let keys = self.deck_rows();
        let sel = self
            .deck
            .filter(|k| keys.contains(k))
            .or_else(|| keys.first().copied());
        let w = usize::from(lw);
        let mut rows: Vec<Row> = Vec::new();
        let open: Vec<_> = self.snap.open_petitions().collect();
        rows.push((
            Line::from(if open.is_empty() {
                span("⚑ no open Petitions", s.dim)
            } else {
                span(
                    format!(
                        "⚑ open Petitions {} · waiting for the Captain's decision",
                        open.len()
                    ),
                    s.red,
                )
            }),
            false,
        ));
        for p in &open {
            let q = fit(&p.question, w.saturating_sub(28));
            rows.push((
                Line::from(vec![
                    span(" ⚑ ", s.red),
                    span(format!("{:<12}", p.id.to_string()), s.base),
                    span(q, s.base),
                    span(format!("  ← {}#{}", p.execution, p.seq), s.dim),
                ]),
                sel == Some(DeckKey::Petition(p.id)),
            ));
        }
        rows.push((Line::default(), false));
        let count = |st: Status| self.snap.execs.iter().filter(|e| e.status == st).count();
        let failed = count(Status::Failed) + count(Status::Diverged);
        let mut head = vec![
            span("executions  ", s.bold),
            span(
                format!(
                    "█ running {} · ▒ parked {} · ░ done {}",
                    count(Status::Running),
                    count(Status::Parked),
                    count(Status::Done)
                ),
                s.dim,
            ),
        ];
        if failed > 0 {
            head.push(span(format!(" · ✗ failed {failed}"), s.red));
        }
        rows.push((Line::from(head), false));
        for e in &self.snap.execs {
            let gs = if matches!(e.status, Status::Failed | Status::Diverged) {
                s.red
            } else {
                s.base
            };
            let origin = if e.origin == Origin::Dream {
                "dream ☾".to_owned()
            } else {
                e.origin.to_string()
            };
            let task = self
                .snap
                .exec_task
                .get(&e.id)
                .and_then(|t| self.snap.task(*t))
                .map_or_else(
                    || "· outside a run".to_owned(),
                    |t| format!("· {}", t.title),
                );
            let mut spans = vec![
                span(format!(" {} ", exec_glyph(e.status)), gs),
                span(format!("{:<9}", e.id.to_string()), s.base),
                span(format!("{:<9}", e.status.to_string()), s.dim),
                span(format!("{origin:<8} "), s.dim),
                span(fit(&e.crew(), 22), s.base),
                span(format!(" {} ", why::clock(&e.started_at)), s.dim),
            ];
            let used: usize = spans.iter().map(|sp| width(&sp.content)).sum();
            spans.push(span(fit(&task, w.saturating_sub(used)), s.dim));
            rows.push((Line::from(spans), sel == Some(DeckKey::Exec(e.id))));
        }
        if self.snap.execs.is_empty() {
            rows.push((Line::from(span("  no executions yet", s.dim)), false));
        }
        list(buf, left, &rows, s);
        put(
            buf,
            Rect {
                y: area.y + area.height - 1,
                height: 1,
                ..left
            },
            0,
            &Line::from(vec![
                span("budget ", s.dim),
                span("░".repeat(20), s.dim),
                span(" unmetered · not counted yet", s.dim),
            ]),
        );
        let cite = match sel {
            Some(DeckKey::Petition(p)) => Cite::Ref(theseus_ledger::Ref::Petition(p)),
            Some(DeckKey::Exec(e)) => Cite::Ref(theseus_ledger::Ref::Exec(e)),
            None => return,
        };
        let mut out = vec![Line::from(span(format!("{cite} · theseus why"), s.dim))];
        out.extend(why_rows(
            &why::chain(self.reader.conn(), &self.bundle, &cite),
            "",
            usize::from(right.width),
            s,
        ));
        if let Some(DeckKey::Petition(_)) = sel {
            out.push(Line::default());
            out.push(Line::from(vec![
                span("a", s.bold),
                span(" or ", s.dim),
                span("Enter", s.bold),
                span(" to answer", s.dim),
            ]));
        }
        let rows: Vec<Row> = out.into_iter().map(|l| (l, false)).collect();
        list(buf, right, &rows, s);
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
        for y in area.y..area.y + area.height {
            buf.set_string(area.x + lw + 1, y, "│", s.dim);
        }
        let watches = self.watches();
        let Some(wi) = self.watch_index(&watches) else {
            put(
                buf,
                right,
                0,
                &Line::from(span(
                    "The log is empty. The engine has not written anything yet.",
                    s.dim,
                )),
            );
            return;
        };
        let wrows: Vec<Row> = watches
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let (sym, name) = if g.watch == Watch::Night {
                    ("☾", "night watch")
                } else {
                    ("☀", "day watch")
                };
                (
                    Line::from(span(
                        format!(" {sym} {} {name} {}", g.short_day(), g.entries.len()),
                        s.base,
                    )),
                    i == wi,
                )
            })
            .collect();
        list(buf, left, &wrows, s);

        let group = &watches[wi];
        let sel = self.entry_index(group);
        let fixes = model::corrections(&self.snap.log);
        let w = usize::from(right.width);
        let night = group.watch == Watch::Night;
        let head = format!(
            "━━ {} · {} ",
            group.short_day(),
            if night {
                "night watch ☾"
            } else {
                "day watch"
            }
        );
        let mut rows: Vec<(Line<'static>, Option<usize>)> = vec![(
            Line::from(span(
                format!("{head}{}", "━".repeat(w.saturating_sub(width(&head)))),
                s.dim,
            )),
            None,
        )];
        for &i in &group.entries {
            let e = &self.snap.log[i];
            let selected = sel == Some(i);
            let captain = e.signer == Signer::Captain;
            let bar = if captain {
                span("▌", s.bold)
            } else {
                span(" ", s.base)
            };
            let time = format!("{}{}", e.time(), if e.dream { "☾" } else { " " });
            let time_style = if selected { s.sel } else { s.dim };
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
                let mut spans = vec![
                    bar.clone(),
                    if k == 0 {
                        span(time.clone(), time_style)
                    } else {
                        span("      ", s.base)
                    },
                    span(" ", s.base),
                ];
                if k == 0 {
                    spans.extend(lead.iter().cloned());
                }
                spans.push(span(t, text_style));
                if k + 1 == n
                    && let Some(link) = &link
                {
                    spans.push(span(link.clone(), s.red));
                }
                rows.push((Line::from(spans), Some(i)));
            }
            // citations, then the signature at the right
            let mut cites = vec![bar.clone(), span("       ", s.base)];
            for (k, c) in e.cites.iter().enumerate() {
                let open = self.log.open == Some((e.id, k));
                let style = if selected && k == self.log.cite.min(e.cites.len() - 1) {
                    s.sel
                } else if open {
                    s.red.add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
                } else {
                    s.dim
                };
                cites.push(span(format!("[{c}]"), style));
                cites.push(span(" ", s.base));
            }
            let sig = signature(&e.signer);
            let used: usize = cites.iter().map(|sp| width(&sp.content)).sum();
            let sig_style = if captain { s.bold } else { s.dim };
            if used + width(&sig) + 2 <= w {
                cites.push(span(" ".repeat(w - used - width(&sig)), s.base));
                cites.push(span(sig, sig_style));
                rows.push((Line::from(cites), Some(i)));
            } else {
                rows.push((Line::from(cites), Some(i)));
                rows.push((
                    Line::from(vec![
                        span(" ".repeat(w.saturating_sub(width(&sig))), s.base),
                        span(sig, sig_style),
                    ]),
                    Some(i),
                ));
            }
            if self.log.open.is_some_and(|(id, _)| id == e.id) {
                for l in why_rows(&self.log.why, "       ┆ ", w, s) {
                    rows.push((l, Some(i)));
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
    }

    // ── Console and footer ──────────────────────────────────────────────────────

    fn console_view(&self, buf: &mut Buffer, area: Rect, s: Sty) -> Option<Position> {
        let c = &self.console;
        let shown: Vec<_> = c.transcript.iter().rev().take(2).rev().collect();
        let w = usize::from(area.width);
        for (k, (who, text)) in shown.iter().enumerate() {
            let (label, ls, ts) = match who {
                Speaker::You => ("you › ", s.dim, s.base),
                Speaker::Theseus => ("theseus › ", s.red, s.base),
                Speaker::Refused => ("✗ ", s.red, s.red),
            };
            let row = 2 - shown.len() + k;
            put(
                buf,
                area,
                row as u16,
                &Line::from(vec![
                    span(label, ls),
                    span(fit(text, w.saturating_sub(width(label))), ts),
                ]),
            );
        }
        let (label, ls) = match c.prompt {
            Prompt::Say => ("you › ".to_owned(), s.dim),
            Prompt::Answer(p) => (format!("⚑ {p} answer › "), s.red),
            Prompt::Correct(e) => (format!("correction request {e} › "), s.red),
        };
        let focused = self.focus == Focus::Console;
        let input = if focused || !c.input.is_empty() {
            span(c.input.clone(), s.base)
        } else {
            span(":  say · /  command", s.dim)
        };
        put(
            buf,
            area,
            2,
            &Line::from(vec![span(label.clone(), ls), input]),
        );
        focused.then(|| {
            let before: String = c.input.chars().take(c.cursor).collect();
            let x = (width(&label) + width(&before)).min(w.saturating_sub(1));
            Position {
                x: area.x + x as u16,
                y: area.y + 2,
            }
        })
    }

    fn footer(&self, buf: &mut Buffer, area: Rect, s: Sty) {
        let keys = match (self.focus, self.view) {
            (Focus::Console, _) => "Enter send · Esc close",
            (_, View::World) => {
                "↑↓ concept · Enter open/relations · Enter on a relation: follow · b back"
            }
            (_, View::Thread) => "↑↓ goals and Tasks on the thread",
            (_, View::Deck) => "↑↓ executions and Petitions · a answer",
            (_, View::Log) => {
                "↑↓ entry · ←→ citation · Enter unfold · c correct · Tab watch · no erasing"
            }
        };
        let global = "1-4 view · : say · p palette · q quit";
        let w = usize::from(area.width);
        let room = w.saturating_sub(width(global) + 2);
        put(
            buf,
            area,
            0,
            &Line::from(vec![span(fit(keys, room), s.dim)]),
        );
        if room > 10 {
            buf.set_string(area.x + (w - width(global)) as u16, area.y, global, s.dim);
        }
    }
}
