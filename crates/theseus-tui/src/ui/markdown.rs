//! Markdown for reading in a terminal, in the three colours of the rest: headings, lists, quotes,
//! code, tables that keep their columns, and links as text. What it does not know it shows as
//! written.

use super::*;

/// A piece of text with one look.
pub(super) type Piece = (String, Style);

/// `text` as rows of at most `w` columns.
pub(super) fn render(text: &str, w: usize, s: Sty) -> Vec<Line<'static>> {
    let lines: Vec<String> = text.lines().map(clean).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    blocks(&lines, w.max(12), s, &mut out);
    while out.last().is_some_and(|l| l.width() == 0) {
        out.pop();
    }
    out
}

/// `line` without what would break a terminal's rows: tabs become spaces, controls go.
pub(super) fn clean(line: &str) -> String {
    line.replace('\t', "    ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

fn code_style(s: Sty) -> Style {
    s.base.bg(s.chosen.bg.unwrap_or(Color::Reset))
}

fn blank(out: &mut Vec<Line<'static>>) {
    if out.last().is_some_and(|l| l.width() > 0) {
        out.push(Line::default());
    }
}

fn blocks(lines: &[&str], w: usize, s: Sty, out: &mut Vec<Line<'static>>) {
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let text = line.trim();
        let indent = line.len() - line.trim_start().len();
        if text.is_empty() {
            blank(out);
            i += 1;
        } else if text.starts_with("<!--") && text.ends_with("-->") {
            i += 1;
        } else if let Some(fence) = fence(text) {
            let from = i + 1;
            let len = lines[from..]
                .iter()
                .position(|l| l.trim().starts_with(fence))
                .unwrap_or(lines.len() - from);
            code(&lines[from..from + len], indent, w, s, out);
            i = from + len + 1;
        } else if let Some((level, title)) = heading(text) {
            blank(out);
            let mut rows = flow(&inline(title, s.bold, s), &[], &[], w);
            if level <= 2
                && let Some(last) = rows.last_mut()
            {
                let rest = w.saturating_sub(last.width() + 1);
                if rest > 0 {
                    last.push_span(span(format!(" {}", "─".repeat(rest)), s.dim));
                }
            }
            out.extend(rows);
            i += 1;
        } else if is_rule(text) {
            out.push(Line::from(span("─".repeat(w), s.dim)));
            i += 1;
        } else if let Some(end) = table(lines, i) {
            draw_table(&lines[i..end], w, s, out);
            i = end;
        } else if text.starts_with('>') {
            let mut inner = Vec::new();
            while i < lines.len()
                && let Some(l) = lines[i].trim_start().strip_prefix('>')
            {
                inner.push(l.strip_prefix(' ').unwrap_or(l));
                i += 1;
            }
            let mut quoted = Vec::new();
            blocks(&inner, w.saturating_sub(2).max(4), s, &mut quoted);
            out.extend(quoted.into_iter().map(|mut l| {
                l.spans.insert(0, span("│ ", s.dim));
                l
            }));
        } else {
            let (lead, first) = item(text).unwrap_or(("", text));
            let mut body = first.to_owned();
            i += 1;
            while i < lines.len() && !starts_block(lines, i) {
                let slash = body.ends_with('\\');
                if slash {
                    body.pop();
                }
                let hard = slash || lines[i - 1].ends_with("  ");
                body.push(if hard { '\n' } else { ' ' });
                body.push_str(lines[i].trim());
                i += 1;
            }
            // a nested item sits under its parent, but never past the middle of a narrow pane
            let pad = " ".repeat(indent.min(w / 3));
            let (lead, body) = match (lead, body.get(..4)) {
                ("", _) => (String::new(), body.as_str()),
                ("·", Some("[ ] ")) => ("☐ ".to_owned(), &body[4..]),
                ("·", Some("[x] " | "[X] ")) => ("☑ ".to_owned(), &body[4..]),
                (lead, _) => (format!("{lead} "), body.as_str()),
            };
            let hang = " ".repeat(width(&lead));
            out.extend(flow(
                &inline(body, s.base, s),
                &[span(pad.clone(), s.base), span(lead, s.dim)],
                &[span(pad, s.base), span(hang, s.base)],
                w,
            ));
        }
    }
}

/// The marker that opens a code block, which also closes it.
fn fence(text: &str) -> Option<&'static str> {
    ["```", "~~~"].into_iter().find(|f| text.starts_with(f))
}

fn heading(text: &str) -> Option<(usize, &str)> {
    let level = text.bytes().take_while(|b| *b == b'#').count();
    let title = text[level..].strip_prefix(' ')?;
    (1..=6)
        .contains(&level)
        .then(|| (level, title.trim().trim_end_matches('#').trim_end()))
}

fn is_rule(text: &str) -> bool {
    ['-', '*', '_'].iter().any(|m| {
        text.chars().filter(|c| c == m).count() >= 3 && text.chars().all(|c| c == *m || c == ' ')
    })
}

/// A list item's marker as it is drawn, and its text.
fn item(text: &str) -> Option<(&str, &str)> {
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| text.strip_prefix(m)) {
        return Some(("·", rest.trim_start()));
    }
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let rest = text[digits..]
        .strip_prefix(". ")
        .or_else(|| text[digits..].strip_prefix(") "))?;
    (1..=9)
        .contains(&digits)
        .then(|| (&text[..=digits], rest.trim_start()))
}

/// Whether line `i` begins something other than more of the paragraph before it.
fn starts_block(lines: &[&str], i: usize) -> bool {
    let text = lines[i].trim();
    text.is_empty()
        || fence(text).is_some()
        || heading(text).is_some()
        || is_rule(text)
        || text.starts_with('>')
        || item(text).is_some()
        || table(lines, i).is_some()
}

fn code(lines: &[&str], indent: usize, w: usize, s: Sty, out: &mut Vec<Line<'static>>) {
    let pad = " ".repeat(indent.min(w / 3));
    let room = w.saturating_sub(pad.len() + 1).max(2);
    let style = code_style(s);
    for line in lines {
        let lead = line.len() - line.trim_start().len();
        for part in chop(&line[lead.min(indent)..], room) {
            out.push(Line::from(vec![
                span(pad.clone(), s.base),
                span(cell(&format!(" {part}"), room + 1), style),
            ]));
        }
    }
}

/// `text` in pieces of at most `max` columns, spaces kept: rows of code.
pub(super) fn chop(text: &str, max: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut w = 0;
    for ch in text.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > max {
            rows.push(String::new());
            w = 0;
        }
        if let Some(row) = rows.last_mut() {
            row.push(ch);
        }
        w += cw;
    }
    rows
}

// ── tables ──────────────────────────────────────────────────────────────────────

/// Where the table that starts on line `i` ends, if one does.
fn table(lines: &[&str], i: usize) -> Option<usize> {
    let rule = lines.get(i + 1)?.trim();
    let is_table = lines[i].contains('|')
        && rule.contains('-')
        && rule.contains('|')
        && rule.chars().all(|c| "|-: ".contains(c));
    let more = lines[i..].iter().take_while(|l| l.contains('|'));
    is_table.then(|| i + more.count())
}

/// The cells of one row: split at each `|` that no backslash escapes.
fn cells(row: &str) -> Vec<String> {
    let row = row.trim();
    let mut chars = row.strip_prefix('|').unwrap_or(row).chars().peekable();
    let (mut out, mut at) = (Vec::new(), String::new());
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                at.push('|');
            }
            '|' => out.push(std::mem::take(&mut at).trim().to_owned()),
            c => at.push(c),
        }
    }
    if !at.trim().is_empty() || out.is_empty() {
        out.push(at.trim().to_owned());
    }
    out
}

/// Narrowest a column gets before the table is shown row by row instead.
const COLUMN: usize = 10;

fn draw_table(lines: &[&str], w: usize, s: Sty, out: &mut Vec<Line<'static>>) {
    let head = cells(lines[0]);
    let n = head.len();
    let row = |line: &str, style: Style| -> Vec<Vec<Piece>> {
        let mut row = cells(line);
        row.resize(n, String::new());
        row.iter().map(|c| inline(c, style, s)).collect()
    };
    let mut rows = vec![row(lines[0], s.bold)];
    rows.extend(lines[2..].iter().map(|l| row(l, s.base)));
    let wide = |c: &[Piece]| c.iter().map(|(t, _)| width(t)).sum::<usize>();
    let need: Vec<usize> = (0..n)
        .map(|c| rows.iter().map(|r| wide(&r[c])).max().unwrap_or(0).max(1))
        .collect();
    let Some(cols) = share(&need, w.saturating_sub(3 * (n - 1))) else {
        // too narrow for columns: each row as a list of what its cells are
        for r in &rows[1..] {
            for (c, value) in r.iter().enumerate().filter(|(_, v)| wide(v) > 0) {
                let mut value = value.clone();
                let label = if c == 0 {
                    for (_, st) in &mut value {
                        *st = st.add_modifier(Modifier::BOLD);
                    }
                    String::new()
                } else {
                    let name: String = rows[0][c].iter().map(|(t, _)| t.as_str()).collect();
                    format!("  {name}: ")
                };
                value.insert(0, (label, s.dim));
                out.extend(flow(&value, &[], &[span("    ", s.base)], w));
            }
        }
        return;
    };
    for (i, r) in rows.iter().enumerate() {
        let parts: Vec<Vec<Line>> = r
            .iter()
            .zip(&cols)
            .map(|(c, &cw)| flow(c, &[], &[], cw))
            .collect();
        for k in 0..parts.iter().map(Vec::len).max().unwrap_or(0) {
            let mut line = Vec::new();
            for (c, part) in parts.iter().enumerate() {
                if c > 0 {
                    line.push(span(" │ ", s.dim));
                }
                let used = part.get(k).map_or(0, Line::width);
                line.extend(part.get(k).into_iter().flat_map(|l| l.spans.clone()));
                if c + 1 < n {
                    line.push(span(" ".repeat(cols[c].saturating_sub(used)), s.base));
                }
            }
            out.push(Line::from(line));
        }
        if i == 0 {
            let rule: Vec<String> = cols.iter().map(|&c| "─".repeat(c)).collect();
            out.push(Line::from(span(rule.join("─┼─"), s.dim)));
        }
    }
}

/// Shares `room` columns out: a column that needs less than an even share gets what it needs,
/// and the wider ones divide what is left. `None`: some would be too narrow to read.
fn share(need: &[usize], room: usize) -> Option<Vec<usize>> {
    let mut cols = need.to_vec();
    if need.iter().sum::<usize>() <= room {
        return Some(cols);
    }
    let mut wide: Vec<usize> = (0..need.len()).collect();
    let mut left = room;
    loop {
        let even = left / wide.len().max(1);
        let (fits, over): (Vec<usize>, Vec<usize>) = wide.iter().partition(|&&c| need[c] <= even);
        if fits.is_empty() {
            for &c in &over {
                cols[c] = even;
            }
            return (even >= COLUMN).then_some(cols);
        }
        left -= fits.iter().map(|&c| need[c]).sum::<usize>();
        wide = over;
    }
}

// ── text ────────────────────────────────────────────────────────────────────────

/// `text` with its emphasis, code and links turned into looks.
fn inline(text: &str, style: Style, s: Sty) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    let mut before = ' ';
    while let Some(c) = rest.chars().next() {
        if let Some((pieces, len)) = marked(rest, before, style, s) {
            if !plain.is_empty() {
                out.push((std::mem::take(&mut plain), style));
            }
            out.extend(pieces);
            before = rest[..len].chars().next_back().unwrap_or(' ');
            rest = &rest[len..];
            continue;
        }
        let mut len = c.len_utf8();
        match rest[len..].chars().next() {
            Some(e) if c == '\\' && e.is_ascii_punctuation() => {
                plain.push(e);
                len += 1;
            }
            _ => plain.push(c),
        }
        before = c;
        rest = &rest[len..];
    }
    if !plain.is_empty() {
        out.push((plain, style));
    }
    out
}

/// The marked-up piece `rest` starts with, and how many bytes it takes. `before` is the
/// character in front of it.
fn marked(rest: &str, before: char, style: Style, s: Sty) -> Option<(Vec<Piece>, usize)> {
    match rest.as_bytes()[0] {
        b'`' => {
            let n = rest.bytes().take_while(|b| *b == b'`').count();
            let len = rest[n..].find(&rest[..n])?;
            let code = code_style(s).add_modifier(style.add_modifier);
            Some((vec![(rest[n..n + len].to_owned(), code)], 2 * n + len))
        }
        m @ (b'*' | b'_') => {
            let n = if rest.as_bytes().get(1) == Some(&m) {
                2
            } else {
                1
            };
            let (mark, inner) = rest.split_at(n);
            // `a_name` and `2 * 3` are no emphasis
            if inner.starts_with(char::is_whitespace) || (m == b'_' && before.is_alphanumeric()) {
                return None;
            }
            let len = inner.match_indices(mark).map(|(i, _)| i).find(|&i| {
                let after = inner[i + n..].chars().next().unwrap_or(' ');
                i > 0
                    && !inner[..i].ends_with(char::is_whitespace)
                    && !(m == b'_' && after.is_alphanumeric())
                    && (n == 2 || after != char::from(m))
            })?;
            let look = if n == 2 {
                Modifier::BOLD
            } else {
                Modifier::ITALIC
            };
            let pieces = inline(&inner[..len], style.add_modifier(look), s);
            Some((pieces, 2 * n + len))
        }
        b'!' if rest.starts_with("![") => {
            let (pieces, len) = link(&rest[1..], style, s)?;
            Some((pieces, len + 1))
        }
        b'[' => link(rest, style, s),
        _ => None,
    }
}

/// `[text](target)`: the text underlined, and after it a target outside the World.
fn link(rest: &str, style: Style, s: Sty) -> Option<(Vec<Piece>, usize)> {
    let mut depth = 0;
    let end = rest.char_indices().find_map(|(i, c)| {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(i)
    })?;
    let target = rest[end + 1..].strip_prefix('(')?;
    let close = target.find(')')?;
    let (text, target) = (&rest[1..end], target[..close].trim());
    let mut pieces = inline(text, style.add_modifier(Modifier::UNDERLINED), s);
    if target.contains("://") && !text.contains(target) {
        pieces.push((format!(" ({target})"), s.dim));
    }
    Some((pieces, end + 2 + close + 1))
}

/// `pieces` wrapped to `max` columns as [`wrap`] does, the first row led by `first` and the
/// others by `rest`. Looks survive a break; a `\n` ends a row.
pub(super) fn flow(
    pieces: &[Piece],
    first: &[Span<'static>],
    rest: &[Span<'static>],
    max: usize,
) -> Vec<Line<'static>> {
    let room = |lead: &[Span]| {
        let used: usize = lead.iter().map(|sp| width(&sp.content)).sum();
        max.saturating_sub(used).max(2)
    };
    let mut max = room(first);
    let all: Vec<(char, Style)> = pieces
        .iter()
        .flat_map(|(t, st)| t.chars().map(|c| (c, *st)))
        .collect();
    let columns = |c: char| c.width().unwrap_or(0);
    let mut rows = Vec::new();
    let mut row: Vec<(char, Style)> = Vec::new();
    let mut w = 0;
    for word in all.split_inclusive(|(c, _)| matches!(c, ' ' | '\n')) {
        let ink = word.iter().filter(|(c, _)| *c != ' ');
        let ink: usize = ink.map(|(c, _)| columns(*c)).sum();
        if w > 0 && w + ink > max && ink <= max {
            rows.push(std::mem::take(&mut row));
            (w, max) = (0, room(rest));
        }
        for &(c, st) in word {
            if c == ' ' && w >= max {
                continue;
            }
            if c == '\n' || w + columns(c) > max {
                rows.push(std::mem::take(&mut row));
                (w, max) = (0, room(rest));
            }
            if c != '\n' {
                row.push((c, st));
                w += columns(c);
            }
        }
    }
    rows.push(row);
    rows.into_iter()
        .enumerate()
        .map(|(i, mut row)| {
            while row.last().is_some_and(|(c, _)| *c == ' ') {
                row.pop();
            }
            let mut spans = if i == 0 { first } else { rest }.to_vec();
            for part in row.chunk_by(|a, b| a.1 == b.1) {
                let text: String = part.iter().map(|(c, _)| c).collect();
                spans.push(span(text, part[0].1));
            }
            spans.retain(|sp| !sp.content.is_empty());
            Line::from(spans)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::{ColorMode, Palette};

    fn sty() -> Sty {
        Sty::new(Ink::new(Palette::default(), ColorMode::TrueColor))
    }

    fn rows(text: &str, w: usize) -> Vec<String> {
        render(text, w, sty())
            .iter()
            .map(|l| l.to_string().trim_end().to_owned())
            .collect()
    }

    #[test]
    fn blocks_keep_their_shape() {
        let text = "# Title\nOne line\nand the next.\n\n- first [link](a.md) `x|y`\n  goes on\n  - nested\n1. one\n\n> said\n\n```rust\nfn a() {\n    b\n}\n```\n---\nend";
        assert_eq!(
            rows(text, 30),
            [
                "Title ────────────────────────",
                "One line and the next.",
                "",
                "· first link x|y goes on",
                "  · nested",
                "1. one",
                "",
                "│ said",
                "",
                " fn a() {",
                "     b",
                " }",
                "──────────────────────────────",
                "end",
            ]
        );
    }

    #[test]
    fn a_table_keeps_its_columns_and_wraps_inside_them() {
        let text = "| Name | What it is |\n|---|:--|\n| `a` | short |\n| b\\|c | words that need more than one row |";
        assert_eq!(
            rows(text, 28),
            [
                "Name │ What it is",
                "─────┼──────────────────────",
                "a    │ short",
                "b|c  │ words that need more",
                "     │ than one row",
            ]
        );
        // too narrow for columns
        let text = "| Name | What | Why |\n|---|---|---|\n| one thing | a thing to do | because it is there |";
        assert_eq!(
            rows(text, 24),
            [
                "one thing",
                "  What: a thing to do",
                "  Why: because it is",
                "    there"
            ]
        );
    }

    #[test]
    fn looks_nest_and_plain_marks_stay() {
        let s = sty();
        let pieces = inline(
            "a **b `c`** snake_case_name 2 * 3 *d* [x](https://e.org)",
            s.base,
            s,
        );
        let look = |t: &str| pieces.iter().find(|(p, _)| p == t).unwrap().1;
        assert!(look("b ").add_modifier.contains(Modifier::BOLD));
        assert!(look("c").add_modifier.contains(Modifier::BOLD));
        assert_eq!(look("c").bg, s.chosen.bg);
        assert_eq!(look(" snake_case_name 2 * 3 "), s.base);
        assert!(look("d").add_modifier.contains(Modifier::ITALIC));
        assert!(look("x").add_modifier.contains(Modifier::UNDERLINED));
        assert_eq!(look(" (https://e.org)"), s.dim);
        // marks with nothing to close them are text
        assert_eq!(inline("**open `x [y](z", s.base, s).len(), 1);
    }

    #[test]
    fn every_row_fits_whatever_the_text() {
        let world = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../world");
        let world = theseus_canon::Bundle::load(world).unwrap();
        for c in world.concepts() {
            for w in [12, 40, 97] {
                for l in render(c.body(), w, sty()) {
                    assert!(l.width() <= w, "{} at {w}: {l}", c.id);
                }
            }
        }
    }
}
