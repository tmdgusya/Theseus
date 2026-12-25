//! What Theseus and its crew write is Markdown. Here it becomes rows, in the three colours and
//! no more: weight makes a heading, the surface colour carries code, a dim line draws a table.
//! Whatever the text says that this does not know how to draw stays on screen as it was written.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use unicode_segmentation::UnicodeSegmentation;

use super::code::{Tone, tones};
use super::*;

/// Columns of a row that lead somewhere: where they start, how many, and the address.
pub(crate) type Link = (u16, u16, Rc<str>);

#[derive(Debug, Clone)]
pub(crate) enum Row {
    Text(Line<'static>, Vec<Link>),
    /// A picture on rows of its own, behind what leads them (a list's indent, a quote's bar).
    Picture {
        lead: Vec<Span<'static>>,
        src: String,
        alt: String,
    },
}

/// The narrowest a table's column gets before the table is told row by row instead.
const CELL: usize = 8;

/// A stretch of text in one style.
#[derive(Debug, Clone)]
struct Seg {
    text: String,
    style: Style,
    link: Option<Rc<str>>,
    kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Code,
    /// `**` that CommonMark left standing. See [`embolden`].
    Stars,
}

/// What a block stands in, and so what leads each of its rows.
enum Frame {
    Quote,
    /// The mark of a list item, until its first row has taken it.
    Item(Option<String>, usize),
}

#[derive(Default)]
struct Table {
    align: Vec<Alignment>,
    rows: Vec<Vec<Vec<Seg>>>,
}

struct Writer<'a> {
    src: &'a str,
    w: usize,
    base: Style,
    s: Sty,
    out: Vec<Row>,
    frames: Vec<Frame>,
    /// The next number of each list that is open; `None`: it has no numbers.
    lists: Vec<Option<u64>>,
    segs: Vec<Seg>,
    /// The styles that emphasis, strong text and headings add, innermost last.
    styles: Vec<Modifier>,
    /// Where the open links go, and where their text began.
    links: Vec<(Option<Rc<str>>, String, usize)>,
    /// The picture being named: its file and what it is said to show.
    picture: Option<(String, String)>,
    code: Option<(String, String)>,
    table: Option<Table>,
}

/// `text` as rows of at most `w` columns, at least one, plain words in `base`.
pub(super) fn rows(text: &str, base: Style, w: usize, s: Sty) -> Vec<Row> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let mut writer = Writer {
        src: text,
        w: w.max(4),
        base,
        s,
        out: Vec::new(),
        frames: Vec::new(),
        lists: Vec::new(),
        segs: Vec::new(),
        styles: Vec::new(),
        links: Vec::new(),
        picture: None,
        code: None,
        table: None,
    };
    let mut events = Parser::new_ext(text, options).into_offset_iter().peekable();
    while let Some((mut event, mut at)) = events.next() {
        // the parser cuts text at each mark it weighed; a mark that was escaped stays apart
        while let Event::Text(t) = &event
            && let Some((Event::Text(more), next)) =
                events.next_if(|(e, next)| matches!(e, Event::Text(_)) && next.start == at.end)
        {
            event = Event::Text(format!("{t}{more}").into());
            at.end = next.end;
        }
        writer.event(event, at);
    }
    writer.flush();
    if writer.out.is_empty() {
        // nothing to draw (no text, or a definition alone): it stands as it was written
        let raw = wrap(text, w).into_iter();
        return raw
            .map(|l| Row::Text(span(l, base).into(), Vec::new()))
            .collect();
    }
    writer.out
}

/// Like [`rows`], where there is no room for pictures: each is named instead.
pub(super) fn lines(text: &str, base: Style, w: usize, s: Sty) -> Vec<Line<'static>> {
    rows(text, base, w, s)
        .into_iter()
        .map(|row| match row {
            Row::Text(line, _) => line,
            Row::Picture { mut lead, src, alt } => {
                lead.push(span(named(&alt, &src), s.dim));
                clip(lead, w)
            }
        })
        .collect()
}

/// A picture in words.
pub(super) fn named(alt: &str, src: &str) -> String {
    match alt.trim() {
        "" => format!("picture · {src}"),
        alt => format!("{alt} · {src}"),
    }
}

impl Writer<'_> {
    fn event(&mut self, event: Event, at: std::ops::Range<usize>) {
        if let Some((_, alt)) = &mut self.picture {
            match event {
                Event::End(TagEnd::Image) => self.end_picture(),
                Event::Text(t) | Event::Code(t) => alt.push_str(&t),
                Event::SoftBreak | Event::HardBreak => alt.push(' '),
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag, at),
            Event::End(tag) => self.end(tag, at),
            Event::Text(t) => match &mut self.code {
                Some((_, code)) => code.push_str(&t),
                None => self.text(&t),
            },
            Event::Code(t) => {
                let style = self.style().bg(self.s.surface);
                self.push(&t, style, Kind::Code);
            }
            Event::SoftBreak | Event::HardBreak => self.push("\n", self.base, Kind::Text),
            Event::InlineHtml(t) => match t.trim_matches(['<', '>', '/', ' ']) {
                "br" => self.push("\n", self.base, Kind::Text),
                _ => self.push(&t, self.s.dim, Kind::Text),
            },
            Event::Html(t) => self.push(&t, self.s.dim, Kind::Text),
            Event::Rule => {
                self.open(at.start);
                let (lead, used) = self.lead();
                let line = span("─".repeat(self.w.saturating_sub(used)), self.s.dim);
                self.row(lead, vec![line], Vec::new());
            }
            Event::TaskListMarker(done) => {
                let mark = if done { "☑ " } else { "☐ " };
                self.push(mark, self.base, Kind::Text);
            }
            Event::FootnoteReference(name) => {
                self.push(&format!("[{name}]"), self.s.dim, Kind::Text);
            }
            // math is off
            Event::InlineMath(t) | Event::DisplayMath(t) => self.push(&t, self.base, Kind::Text),
        }
    }

    fn start(&mut self, tag: Tag, at: std::ops::Range<usize>) {
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => self.open(at.start),
            Tag::Heading { .. } => {
                self.open(at.start);
                self.styles.push(Modifier::BOLD);
            }
            Tag::BlockQuote(_) => {
                self.open(at.start);
                self.frames.push(Frame::Quote);
            }
            Tag::CodeBlock(kind) => {
                self.open(at.start);
                let lang = match &kind {
                    CodeBlockKind::Fenced(info) => info.split([' ', ',', '{']).next(),
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((lang.unwrap_or_default().to_owned(), String::new()));
            }
            Tag::List(first) => {
                self.open(at.start);
                self.lists.push(first);
            }
            Tag::Item => {
                self.open(at.start);
                let mark = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "– ".to_owned(),
                };
                let cols = width(&mark);
                self.frames.push(Frame::Item(Some(mark), cols));
            }
            Tag::FootnoteDefinition(name) => {
                self.open(at.start);
                let mark = format!("[{name}] ");
                let cols = width(&mark);
                self.frames.push(Frame::Item(Some(mark), cols));
            }
            Tag::Table(align) => {
                self.open(at.start);
                self.table = Some(Table {
                    align,
                    rows: Vec::new(),
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(t) = &mut self.table {
                    t.rows.push(Vec::new());
                }
            }
            Tag::Emphasis => self.styles.push(Modifier::ITALIC),
            Tag::Strong => self.styles.push(Modifier::BOLD),
            // one ~ is a range (1~3), not a strike
            Tag::Strikethrough if !self.src[at.start..].starts_with("~~") => {
                self.push("~", self.style(), Kind::Text);
                self.styles.push(Modifier::empty());
            }
            Tag::Strikethrough => self.styles.push(Modifier::CROSSED_OUT),
            Tag::Link { dest_url, .. } => {
                self.links
                    .push((address(&dest_url), dest_url.to_string(), self.segs.len()));
            }
            Tag::Image { dest_url, .. } => {
                self.picture = Some((dest_url.to_string(), String::new()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd, at: std::ops::Range<usize>) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(level) => {
                let from = self.out.len();
                self.flush();
                self.styles.pop();
                if level == pulldown_cmark::HeadingLevel::H1 {
                    let wide = |r: &Row| match r {
                        Row::Text(line, _) => line.width(),
                        Row::Picture { .. } => 0,
                    };
                    let w = self.out[from..].iter().map(wide).max().unwrap_or(0);
                    let (lead, used) = self.lead();
                    let w = w.saturating_sub(used);
                    if w > 0 {
                        let line = span("─".repeat(w), self.s.dim);
                        self.row(lead, vec![line], Vec::new());
                    }
                }
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.frames.pop();
            }
            TagEnd::Item | TagEnd::FootnoteDefinition => {
                self.flush();
                if let Some(Frame::Item(Some(_), _)) = self.frames.last() {
                    // an empty item still has its mark
                    let (lead, _) = self.lead();
                    self.row(lead, Vec::new(), Vec::new());
                }
                self.frames.pop();
            }
            TagEnd::List(_) => {
                self.lists.pop();
            }
            TagEnd::CodeBlock => {
                if let Some((lang, code)) = self.code.take() {
                    self.code_block(&lang, code.trim_end_matches('\n'));
                }
            }
            TagEnd::TableCell => {
                let cell = embolden(std::mem::take(&mut self.segs));
                if let Some(row) = self.table.as_mut().and_then(|t| t.rows.last_mut()) {
                    row.push(cell);
                }
            }
            TagEnd::Table => {
                if let Some(t) = self.table.take() {
                    self.draw_table(t);
                }
            }
            TagEnd::Emphasis | TagEnd::Strong => {
                self.styles.pop();
            }
            TagEnd::Strikethrough => {
                self.styles.pop();
                if !self.src[at.start..].starts_with("~~") {
                    self.push("~", self.style(), Kind::Text);
                }
            }
            TagEnd::Link => {
                let Some((to, dest, from)) = self.links.pop() else {
                    return;
                };
                let from = from.min(self.segs.len());
                let said: String = self.segs[from..].iter().map(|s| s.text.as_str()).collect();
                // where it goes is on screen too, unless the text says so already
                let shown = dest.trim_start_matches("mailto:");
                if said.trim() != shown && !shown.is_empty() {
                    self.segs.push(Seg {
                        text: format!(" ({shown})"),
                        style: self.s.dim,
                        link: to,
                        kind: Kind::Text,
                    });
                }
            }
            _ => {}
        }
    }

    /// The style of plain words here.
    fn style(&self) -> Style {
        self.styles
            .iter()
            .fold(self.base, |st, m| st.add_modifier(*m))
    }

    fn push(&mut self, text: &str, style: Style, kind: Kind) {
        let link = self.links.last();
        let style = match link {
            Some(_) => style.add_modifier(Modifier::UNDERLINED),
            None => style,
        };
        self.segs.push(Seg {
            text: text.to_owned(),
            style,
            link: link.and_then(|l| l.0.clone()),
            kind,
        });
    }

    /// Plain words: addresses in them lead somewhere, and `**` is kept apart.
    fn text(&mut self, text: &str) {
        let style = self.style();
        for (i, part) in text.split("**").enumerate() {
            if i > 0 {
                self.push("**", style, Kind::Stars);
            }
            let mut rest = part;
            while self.links.is_empty()
                && let Some((from, len)) = bare_address(rest)
            {
                let (before, tail) = rest.split_at(from);
                let (url, tail) = tail.split_at(len);
                self.push(before, style, Kind::Text);
                self.links.push((address(url), String::new(), 0));
                self.push(url, style, Kind::Text);
                self.links.pop();
                rest = tail;
            }
            if !rest.is_empty() {
                self.push(rest, style, Kind::Text);
            }
        }
    }

    /// A block begins at `at` in the source: what is written so far ends, and the blank line the
    /// author left between the two is kept.
    fn open(&mut self, at: usize) {
        self.flush();
        let line = self.src[..at].rfind('\n').unwrap_or(0);
        let above = self.src[..line].rsplit('\n').next().unwrap_or_default();
        let blank = above.chars().all(|c| c.is_whitespace() || c == '>');
        let begun = matches!(self.frames.last(), Some(Frame::Item(Some(_), _)));
        if self.out.is_empty() || !blank || begun {
            return;
        }
        let bare = |r: &Row| matches!(r, Row::Text(l, _) if l.spans.iter().all(|s| matches!(s.content.trim(), "" | "┆")));
        if !self.out.last().is_some_and(bare) {
            let (lead, _) = self.lead();
            self.row(lead, Vec::new(), Vec::new());
        }
    }

    /// What leads the next row, and how many columns it takes.
    fn lead(&mut self) -> (Vec<Span<'static>>, usize) {
        let mut out = Vec::new();
        for f in &mut self.frames {
            out.push(match f {
                Frame::Quote => span("┆ ", self.s.dim),
                Frame::Item(mark, cols) => match mark.take() {
                    Some(mark) => span(mark, self.s.dim),
                    None => span(" ".repeat(*cols), self.s.base),
                },
            });
        }
        let used = out.iter().map(|s| width(&s.content)).sum();
        (out, used)
    }

    /// What a block has left of the width. At the bottom of a deep nest it still has a little.
    fn room(&self) -> usize {
        let used: usize = self
            .frames
            .iter()
            .map(|f| match f {
                Frame::Quote => 2,
                Frame::Item(_, cols) => *cols,
            })
            .sum();
        self.w.saturating_sub(used).max(4)
    }

    fn row(&mut self, mut lead: Vec<Span<'static>>, text: Vec<Span<'static>>, links: Vec<Link>) {
        lead.extend(text);
        self.out.push(Row::Text(Line::from(lead), links));
    }

    /// Writes the words gathered so far.
    fn flush(&mut self) {
        let mut segs = embolden(std::mem::take(&mut self.segs));
        if let Some(last) = segs.last_mut() {
            last.text.truncate(last.text.trim_end().len());
        }
        if segs.iter().all(|s| s.text.is_empty()) {
            return;
        }
        for line in flow(&segs, self.room()) {
            let (lead, used) = self.lead();
            let (text, links) = laid(line, used);
            self.row(lead, text, links);
        }
    }

    fn end_picture(&mut self) {
        let Some((src, alt)) = self.picture.take() else {
            return;
        };
        if self.table.is_some() {
            // no room in a cell
            let link = address(&src);
            self.segs.push(Seg {
                text: named(&alt, &src),
                style: self.s.dim,
                link,
                kind: Kind::Text,
            });
            return;
        }
        self.flush();
        let (lead, _) = self.lead();
        self.out.push(Row::Picture { lead, src, alt });
    }

    /// Code on the surface colour, as wide as there is room, its language above it.
    fn code_block(&mut self, lang: &str, code: &str) {
        let on = |st: Style| st.bg(self.s.surface).remove_modifier(Modifier::BOLD);
        let (base, dim) = (on(self.base), on(self.s.dim));
        let room = self.room();
        // a column of surface on each side
        let max = room.saturating_sub(2).max(1);
        let mut rows = Vec::new();
        if !lang.is_empty() {
            rows.push(vec![span(fit(lang, max), dim)]);
        }
        for line in tones(lang, &code.replace('\t', "    ")) {
            let segs: Vec<Seg> = line
                .into_iter()
                .map(|(text, tone)| Seg {
                    text,
                    style: match tone {
                        Tone::Plain => base,
                        Tone::Keyword => base.add_modifier(Modifier::BOLD),
                        Tone::Quiet => dim,
                    },
                    link: None,
                    kind: Kind::Code,
                })
                .collect();
            rows.extend(broken(&segs, max, dim));
        }
        for row in rows {
            let used: usize = row.iter().map(|s| width(&s.content)).sum();
            let mut text = vec![span(" ", base)];
            text.extend(row);
            text.push(span(" ".repeat(room.saturating_sub(used + 1)), base));
            let (lead, _) = self.lead();
            self.row(lead, text, Vec::new());
        }
    }

    fn draw_table(&mut self, t: Table) {
        let n = t.align.len();
        let Some((head, body)) = t.rows.split_first() else {
            return;
        };
        let room = self.room();
        let natural: Vec<usize> = (0..n)
            .map(|c| {
                let cell = |r: &Vec<Vec<Seg>>| r.get(c).map_or(0, |segs| widest(segs));
                t.rows.iter().map(cell).max().unwrap_or(0).max(1)
            })
            .collect();
        let gaps = 3 * n.saturating_sub(1);
        let mut cols = natural.clone();
        // the widest column gives way first
        while cols.iter().sum::<usize>() + gaps > room {
            match cols.iter_mut().max() {
                Some(c) if *c > CELL => *c -= 1,
                _ => return self.tell_table(head, body),
            }
        }
        let bold = |segs: &Vec<Seg>| -> Vec<Seg> {
            segs.iter()
                .cloned()
                .map(|mut s| {
                    s.style = s.style.add_modifier(Modifier::BOLD);
                    s
                })
                .collect()
        };
        let head: Vec<Vec<Seg>> = head.iter().map(bold).collect();
        let rule = |ch: &str| {
            let cells: Vec<String> = cols.iter().map(|c| ch.repeat(*c)).collect();
            cells.join(&format!("{ch}┼{ch}"))
        };
        // rows that wrap run into each other without a line between them
        let wraps = cols != natural;
        for (i, row) in std::iter::once(&head).chain(body).enumerate() {
            if i == 1 || (i > 1 && wraps) {
                let (lead, _) = self.lead();
                let rule = rule(if i == 1 { "─" } else { "┄" });
                self.row(lead, vec![span(rule, self.s.dim)], Vec::new());
            }
            let cells: Vec<Vec<Vec<Seg>>> = (0..n)
                .map(|c| row.get(c).map_or_else(Vec::new, |s| flow(s, cols[c])))
                .collect();
            let high = cells.iter().map(Vec::len).max().unwrap_or(0).max(1);
            for k in 0..high {
                let (lead, mut used) = self.lead();
                let (mut text, mut links) = (Vec::new(), Vec::new());
                for (c, cell) in cells.iter().enumerate() {
                    if c > 0 {
                        text.push(span(" │ ", self.s.dim));
                        used += 3;
                    }
                    let line = cell.get(k).cloned().unwrap_or_default();
                    let free = cols[c].saturating_sub(widest(&line));
                    let before = match t.align[c] {
                        Alignment::Right => free,
                        Alignment::Center => free / 2,
                        _ => 0,
                    };
                    text.push(span(" ".repeat(before), self.base));
                    let (spans, to) = laid(line, used + before);
                    text.extend(spans);
                    links.extend(to);
                    text.push(span(" ".repeat(free - before), self.base));
                    used += cols[c];
                }
                self.row(lead, text, links);
            }
        }
    }

    /// A table too wide to draw, one row after the other, each cell behind its heading.
    fn tell_table(&mut self, head: &[Vec<Seg>], body: &[Vec<Vec<Seg>>]) {
        for (i, row) in body.iter().enumerate() {
            if i > 0 {
                let (lead, _) = self.lead();
                self.row(lead, Vec::new(), Vec::new());
            }
            for (c, cell) in row.iter().enumerate() {
                let name: String = head
                    .get(c)
                    .into_iter()
                    .flatten()
                    .map(|s| s.text.as_str())
                    .collect();
                if !name.is_empty() {
                    self.push(&format!("{name}: "), self.s.dim, Kind::Text);
                }
                self.segs.extend(cell.iter().cloned());
                self.flush();
            }
        }
    }
}

/// CommonMark does not close `**` between punctuation and a letter, which is where a word ends
/// in a language that glues its particles on (`**alias(name)**` and a Korean particle). The
/// author meant bold, so a pair left standing is taken as one.
fn embolden(mut segs: Vec<Seg>) -> Vec<Seg> {
    let mut opened: Option<usize> = None;
    for i in 0..segs.len() {
        if segs[i].kind != Kind::Stars {
            if segs[i].text == "\n" && segs.get(i + 1).is_some_and(|s| s.text == "\n") {
                opened = None;
            }
            continue;
        }
        let solid = |s: Option<&Seg>, last: bool| {
            let ch = s.and_then(|s| match last {
                true => s.text.chars().next_back(),
                false => s.text.chars().next(),
            });
            ch.is_some_and(|c| !c.is_whitespace())
        };
        match opened {
            Some(from) if i > from + 1 && solid(segs.get(i - 1), true) => {
                for s in &mut segs[from..=i] {
                    s.style = s.style.add_modifier(Modifier::BOLD);
                }
                segs[from].text.clear();
                segs[i].text.clear();
                opened = None;
            }
            _ if solid(segs.get(i + 1), false) => opened = Some(i),
            _ => {}
        }
    }
    segs.retain(|s| !s.text.is_empty());
    segs
}

/// The widest line of `segs` as written.
fn widest(segs: &[Seg]) -> usize {
    let text: String = segs.iter().map(|s| s.text.as_str()).collect();
    text.split('\n').map(width).max().unwrap_or(0)
}

/// Adds `g` to `line`, to its last stretch when it looks the same.
fn add(line: &mut Vec<Seg>, g: &str, like: &Seg) {
    match line.last_mut() {
        Some(last) if last.style == like.style && last.link == like.link => last.text.push_str(g),
        _ => line.push(Seg {
            text: g.to_owned(),
            ..like.clone()
        }),
    }
}

/// Greedy wrap by columns, breaking at spaces when it can and anywhere when it must.
fn flow(segs: &[Seg], max: usize) -> Vec<Vec<Seg>> {
    // letters with the stretch each belongs to, so that a word may change its style midway
    let letters: Vec<(&str, usize, &Seg)> = segs
        .iter()
        .flat_map(|s| s.text.graphemes(true).map(move |g| (g, width(g), s)))
        .filter(|(g, ..)| *g == "\n" || !g.chars().any(char::is_control))
        .collect();
    let mut out = vec![Vec::new()];
    let mut w = 0;
    let mut i = 0;
    while i < letters.len() {
        if letters[i].0 == "\n" {
            out.push(Vec::new());
            w = 0;
            i += 1;
            continue;
        }
        let blank = |g: &str| g == " " || g == "\n";
        let end = letters[i..]
            .iter()
            .position(|(g, ..)| blank(g))
            .map_or(letters.len(), |n| i + n);
        let word: usize = letters[i..end].iter().map(|l| l.1).sum();
        if w + word > max && w > 0 && word <= max {
            out.push(Vec::new());
            w = 0;
        }
        for (g, gw, seg) in &letters[i..end] {
            if w + gw > max && w > 0 {
                out.push(Vec::new());
                w = 0;
            }
            if let Some(line) = out.last_mut() {
                add(line, g, seg);
            }
            w += gw;
        }
        i = end;
        // a space that does not fit is where the line ends
        while i < letters.len() && letters[i].0 == " " {
            if w < max
                && let Some(line) = out.last_mut()
            {
                add(line, " ", letters[i].2);
                w += 1;
            }
            i += 1;
        }
    }
    for line in &mut out {
        while let Some(last) = line.last_mut() {
            last.text.truncate(last.text.trim_end().len());
            if !last.text.is_empty() {
                break;
            }
            line.pop();
        }
    }
    out
}

/// A line of code broken where the room ends. What goes on below says so.
fn broken(segs: &[Seg], max: usize, dim: Style) -> Vec<Vec<Span<'static>>> {
    let mut out: Vec<Vec<Span<'static>>> = Vec::new();
    let mut line: Vec<Seg> = Vec::new();
    let mut w = 0;
    let mut end = |line: &mut Vec<Seg>| {
        let mut row = Vec::new();
        if !out.is_empty() {
            row.push(span("↪ ", dim));
        }
        row.extend(line.drain(..).map(|s| span(s.text, s.style)));
        out.push(row);
    };
    for s in segs {
        for g in s.text.graphemes(true) {
            if g.chars().any(char::is_control) {
                continue;
            }
            let gw = width(g);
            if w + gw > max && w > 2 {
                end(&mut line);
                w = 2;
            }
            add(&mut line, g, s);
            w += gw;
        }
    }
    end(&mut line);
    out
}

/// A wrapped line as spans, and the links in it, the first column being `from`.
fn laid(line: Vec<Seg>, from: usize) -> (Vec<Span<'static>>, Vec<Link>) {
    let mut at = from;
    let (mut spans, mut links) = (Vec::new(), Vec::new());
    for s in line {
        let w = width(&s.text);
        if let Some(to) = s.link {
            links.push((at as u16, w as u16, to));
        }
        at += w;
        spans.push(span(s.text, s.style));
    }
    (spans, links)
}

/// The first web address written out in `text`: where it starts and how long it is. The
/// punctuation of the sentence around it is not part of it.
fn bare_address(text: &str) -> Option<(usize, usize)> {
    let from = ["https://", "http://"]
        .iter()
        .filter_map(|s| text.find(s))
        .min()?;
    let tail = &text[from..];
    let stop =
        |c: char| c.is_whitespace() || c.is_control() || "<>\"`".contains(c) || !c.is_ascii();
    let mut url = &tail[..tail.find(stop).unwrap_or(tail.len())];
    loop {
        let cut = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
        let cut = match cut.strip_suffix(')') {
            Some(c) if c.matches('(').count() <= c.matches(')').count() => c,
            _ => cut,
        };
        if cut.len() == url.len() {
            break;
        }
        url = cut;
    }
    Some((from, url.len()))
}

/// The file `path` names, seen from the project (Theseus works in it): `file://`, `~/` and
/// `%20` are understood.
pub(super) fn file(path: &str) -> PathBuf {
    let path = path.strip_prefix("file://").unwrap_or(path);
    let mut bytes = Vec::with_capacity(path.len());
    let raw = path.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        let hex = |b: &[u8]| u8::from_str_radix(std::str::from_utf8(b).ok()?, 16).ok();
        match raw
            .get(i + 1..i + 3)
            .filter(|_| raw[i] == b'%')
            .and_then(hex)
        {
            Some(b) => {
                bytes.push(b);
                i += 3;
            }
            None => {
                bytes.push(raw[i]);
                i += 1;
            }
        }
    }
    // a name with a % of its own
    let path = String::from_utf8(bytes)
        .ok()
        .filter(|p| p == path || !Path::new(path).exists())
        .unwrap_or_else(|| path.to_owned());
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => PathBuf::from(path),
    }
}

/// What a terminal opens for `dest`: a web or mail address, or a file that is there. Nothing in
/// it can end the escape sequence it is sent in.
pub(super) fn address(dest: &str) -> Option<Rc<str>> {
    let quoted = |text: &str| {
        text.bytes().fold(String::new(), |mut out, b| {
            match b {
                b'!'..=b'~' if b != b'"' && b != b'<' && b != b'>' => out.push(char::from(b)),
                _ => out.push_str(&format!("%{b:02X}")),
            }
            out
        })
    };
    let low = dest.to_ascii_lowercase();
    if ["https://", "http://", "mailto:"]
        .iter()
        .any(|s| low.starts_with(s))
    {
        return Some(quoted(dest).into());
    }
    let path = file(dest.split('#').next().filter(|p| !p.is_empty())?);
    let path = std::path::absolute(path).ok().filter(|p| p.exists())?;
    let path = path.to_str()?.replace('%', "%25");
    Some(format!("file://{}", quoted(&path)).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::{AEGEAN, ColorMode};

    fn sty() -> Sty {
        Sty::new(Ink::new(AEGEAN, ColorMode::TrueColor))
    }

    fn drawn(text: &str, w: usize) -> Vec<Line<'static>> {
        let s = sty();
        let out = lines(text, s.base, w, s);
        for l in &out {
            assert!(l.width() <= w, "{l} is wider than {w}");
        }
        out
    }

    fn said(text: &str, w: usize) -> Vec<String> {
        let line = |l: &Line| l.to_string().trim_end().to_owned();
        drawn(text, w).iter().map(line).collect()
    }

    /// The words of `text` that carry `m`.
    fn with(text: &str, m: Modifier) -> String {
        drawn(text, 80)
            .iter()
            .flat_map(|l| l.spans.clone())
            .filter(|s| s.style.add_modifier.contains(m))
            .map(|s| s.content.into_owned())
            .collect()
    }

    #[test]
    fn emphasis_is_weight_and_the_marks_are_gone() {
        assert_eq!(said("a **b** *c* ~~d~~ `e`", 80), ["a b c d e"]);
        assert_eq!(with("a **b** *c*", Modifier::BOLD), "b");
        assert_eq!(with("a **b** *c*", Modifier::ITALIC), "c");
        assert_eq!(with("a ~~b~~", Modifier::CROSSED_OUT), "b");
        let code = &drawn("a `b`", 80)[0].spans[1];
        assert_eq!(
            (code.content.as_ref(), code.style.bg),
            ("b", Some(sty().surface))
        );
    }

    /// Non-ASCII on purpose: particles are glued to the word before them.
    #[test]
    fn bold_closes_before_a_korean_particle() {
        let text = "`deep`은 **모델 별칭(alias)**입니다. **\"인용\"**은 1~3개, 4~5개";
        assert_eq!(with(text, Modifier::BOLD), "모델 별칭(alias)\"인용\"");
        assert_eq!(with(text, Modifier::CROSSED_OUT), "");
        assert_eq!(
            said(text, 80),
            ["deep은 모델 별칭(alias)입니다. \"인용\"은 1~3개, 4~5개"]
        );
    }

    #[test]
    fn what_is_not_emphasis_stays_as_written() {
        for text in [
            "2 ** 3 ** 4",
            "a ** b",
            "**open",
            "glob/**/x and **",
            "~/a and ~/b",
        ] {
            assert_eq!(said(text, 80), [text]);
            assert_eq!(with(text, Modifier::BOLD), "");
        }
        assert_eq!(said(r"\*\*a\*\*", 80), ["**a**"]);
        assert_eq!(said("a <b> c", 80), ["a <b> c"]);
    }

    #[test]
    fn blocks_keep_the_blank_lines_they_were_given() {
        let text = "# One\ntext\nmore\n\n\n- a\n- b\n  1. c\n\n  d\n- [x] e\n- [ ] f\n\n> q\n>\n> r\n\n---\nend";
        assert_eq!(
            said(text, 20),
            [
                "One",
                "───",
                "text",
                "more",
                "",
                "– a",
                "– b",
                "  1. c",
                "",
                "  d",
                "– ☑ e",
                "– ☐ f",
                "",
                "┆ q",
                "┆",
                "┆ r",
                "",
                "────────────────────",
                "end"
            ]
        );
    }

    #[test]
    fn a_long_item_hangs_under_its_first_word() {
        assert_eq!(
            said("- one two three\n10. four five", 9),
            ["– one two", "  three", "10. four", "    five"]
        );
    }

    #[test]
    fn code_lies_on_the_surface_and_loses_nothing() {
        let rows = drawn("```rust\nfn a() {\n\tlet b = 1; // c\n}\n```", 14);
        let text: Vec<String> = rows.iter().map(ToString::to_string).collect();
        assert_eq!(
            text,
            [
                " rust         ",
                " fn a() {     ",
                "     let b =  ",
                " ↪ 1; // c    ",
                " }            "
            ]
        );
        let surface = Some(sty().surface);
        assert!(
            rows.iter()
                .flat_map(|l| &l.spans)
                .all(|s| s.style.bg == surface)
        );
        // an answer still being given has not closed its fence yet
        assert_eq!(said("```\n**a**", 10), [" **a**"]);
    }

    #[test]
    fn a_table_lines_up_then_wraps_then_is_told() {
        let text = "| Name | Cost |\n|---|--:|\n| **oar** | 5 |\n| black sail | 120 |";
        assert_eq!(
            said(text, 40),
            [
                "Name       │ Cost",
                "───────────┼─────",
                "oar        │    5",
                "black sail │  120"
            ]
        );
        assert_eq!(
            said(text, 16),
            [
                "Name      │ Cost",
                "──────────┼─────",
                "oar       │    5",
                "┄┄┄┄┄┄┄┄┄┄┼┄┄┄┄┄",
                "black     │  120",
                "sail      │"
            ]
        );
        assert_eq!(
            said(text, 13),
            [
                "Name: oar",
                "Cost: 5",
                "",
                "Name: black",
                "sail",
                "Cost: 120"
            ]
        );
    }

    #[test]
    fn a_link_says_where_it_goes_and_leads_there() {
        let s = sty();
        let row = |text: &str| match rows(text, s.base, 80, s).remove(0) {
            Row::Text(line, links) => (line.to_string(), links),
            Row::Picture { .. } => panic!("a picture"),
        };
        let (line, links) = row("see [the docs](https://a.b/c).");
        assert_eq!(line, "see the docs (https://a.b/c).");
        assert_eq!(links[0], (4, 8, "https://a.b/c".into()));
        let (line, links) = row("(at https://a.b/c_(d)), or **https://e.f**.");
        assert_eq!(line, "(at https://a.b/c_(d)), or https://e.f.");
        let to: Vec<&str> = links.iter().map(|l| &*l.2).collect();
        assert_eq!(to, ["https://a.b/c_(d)", "https://e.f"]);
        // nothing gets out of the escape sequence, and nothing else is opened
        assert_eq!(&*address("https://a\u{1b}\\b").unwrap(), "https://a%1B\\b");
        assert_eq!(address("javascript:alert(1)"), None);
        assert!(address("Cargo.toml#x").unwrap().starts_with("file:///"));
    }

    #[test]
    fn a_picture_has_rows_of_its_own() {
        let s = sty();
        let rows = rows("Look: ![the *moon*](a%20b.png) there", s.base, 80, s);
        let [Row::Text(..), Row::Picture { src, alt, .. }, Row::Text(..)] = &rows[..] else {
            panic!("{rows:?}");
        };
        assert_eq!((src.as_str(), alt.as_str()), ("a%20b.png", "the moon"));
        assert_eq!(file(src), Path::new("a b.png"));
    }

    #[test]
    fn any_width_and_any_text_can_be_drawn() {
        let text = "# h\n> - a `b c` 한글\n>   ```js\n>   x\n>   ```\n\n|a|b|\n|-|-|\n|c|\n\n[^1]\n\n[^1]: n\n<div>\n\n-\n\u{7}";
        for w in 4..40 {
            let s = sty();
            assert!(!rows(text, s.base, w, s).is_empty());
        }
        assert_eq!(said("", 10), [""]);
        assert_eq!(said("[a]: https://b.c", 20), ["[a]: https://b.c"]);
    }
}
