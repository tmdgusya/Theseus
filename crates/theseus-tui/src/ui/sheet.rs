//! The pages of `sheet.rs` as they are drawn: a head that stays, and rows that scroll under it.
//! A diff keeps to the three colours: what was added is ink, what was removed is dim and struck
//! out, what stayed is dim, and red still means only "act now".

use super::*;
use crate::changed::{Part, Seen};
use crate::git::Change;
use crate::reader::Ended;
use crate::sheet::{Loaded, Page};
use crate::story;
use theseus_canon::{Bundle, Commit, Commits, ConceptId, Measure};
use theseus_lang::Lang;
use theseus_ledger::TaskId;

/// A piece of text with one look.
type Piece = (String, Style);

/// `line` without what would break a terminal's rows: tabs become spaces, controls go.
fn clean(line: &str) -> String {
    line.replace('\t', "    ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// `text` in pieces of at most `max` columns, spaces kept: rows of code.
fn chop(text: &str, max: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut w = 0;
    for ch in text.graphemes(true) {
        let cw = width(ch);
        if w + cw > max {
            rows.push(String::new());
            w = 0;
        }
        if let Some(row) = rows.last_mut() {
            row.push_str(ch);
        }
        w += cw;
    }
    rows
}

/// `pieces` wrapped to `max` columns as [`wrap`] does, the first row led by `first` and the
/// others by `rest`. Looks survive a break; a `\n` ends a row.
fn flow(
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
    let all: Vec<(&str, Style)> = pieces
        .iter()
        .flat_map(|(t, st)| t.graphemes(true).map(|c| (c, *st)))
        .collect();
    let mut rows = Vec::new();
    let mut row: Vec<(&str, Style)> = Vec::new();
    let mut w = 0;
    for word in all.split_inclusive(|(c, _)| matches!(*c, " " | "\n")) {
        let ink = word.iter().filter(|(c, _)| *c != " ");
        let ink: usize = ink.map(|(c, _)| width(c)).sum();
        if w > 0 && w + ink > max && ink <= max {
            rows.push(std::mem::take(&mut row));
            (w, max) = (0, room(rest));
        }
        for &(c, st) in word {
            if c == " " && w >= max {
                continue;
            }
            if c == "\n" || w + width(c) > max {
                rows.push(std::mem::take(&mut row));
                (w, max) = (0, room(rest));
            }
            if c != "\n" {
                row.push((c, st));
                w += width(c);
            }
        }
    }
    rows.push(row);
    rows.into_iter()
        .enumerate()
        .map(|(i, mut row)| {
            while row.last().is_some_and(|(c, _)| *c == " ") {
                row.pop();
            }
            let mut spans = if i == 0 { first } else { rest }.to_vec();
            for part in row.chunk_by(|a, b| a.1 == b.1) {
                let text: String = part.iter().map(|(c, _)| *c).collect();
                spans.push(span(text, part[0].1));
            }
            spans.retain(|sp| !sp.content.is_empty());
            Line::from(spans)
        })
        .collect()
}

/// A number as a person writes it: `1,200`, `3.5`.
fn number(n: f64) -> String {
    let text = format!("{:.2}", n.abs());
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let (whole, part) = text.split_at(text.find('.').unwrap_or(text.len()));
    let mut out = String::new();
    for (i, d) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    format!("{}{out}{part}", if n < 0.0 { "-" } else { "" })
}

/// When a goal is due and how far its measures are, `label  value` like the why chain's fields;
/// nothing for a concept that has neither.
pub(super) fn standing(c: &Concept, w: usize, s: Sty) -> Vec<Line<'static>> {
    const BAR: usize = 10;
    let mut out = Vec::new();
    let label = |text: &str| span(cell(text, 10.max(width(text) + 1)), s.dim);
    if let Some(due) = &c.due {
        out.push(Line::from(vec![
            label(s.lang.pages.due),
            span(clean(due), s.base),
        ]));
    }
    let names = c.measures.iter().filter_map(|m| match m {
        Measure::Gauge { name, .. } => Some(width(name)),
        Measure::Text(_) => None,
    });
    let name_w = names.max().unwrap_or(0).min(w / 3);
    for (i, m) in c.measures.iter().enumerate() {
        let lead = label(if i == 0 { s.lang.pages.measures } else { "" });
        match m {
            Measure::Gauge {
                name,
                current,
                target,
                unit,
            } => {
                let unit = unit.as_ref().map_or_else(String::new, |u| format!(" {u}"));
                let mut line = vec![lead, span(format!("{}  ", cell(name, name_w)), s.base)];
                let mut value = vec![span(
                    format!("{} / {}{unit}", number(*current), number(*target)),
                    s.bold,
                )];
                if let Some(share) = m.share() {
                    // full only once the target is reached
                    let full = (share * BAR as f64) as usize;
                    value.push(span(format!("  {}", "▓".repeat(full)), s.base));
                    value.push(span("░".repeat(BAR - full), s.dim));
                }
                let used =
                    |spans: &[Span]| spans.iter().map(|sp| width(&sp.content)).sum::<usize>();
                if used(&line) + used(&value) > w {
                    out.push(Line::from(line));
                    line = vec![span(" ".repeat(12), s.base)];
                }
                line.extend(value);
                out.push(Line::from(line));
            }
            Measure::Text(text) => {
                out.extend(flow(&[(clean(text), s.base)], &[lead], &[label("")], w));
            }
        }
    }
    out
}

/// `2026-12-19 14:03`, on the operator's clock.
fn when(c: &Commit) -> String {
    let at = c.utc().unwrap_or_else(|| c.date.clone());
    crate::when::moment(&at)
}

pub(super) fn abbrev(hash: &str) -> &str {
    hash.get(..7).unwrap_or(hash)
}

/// What a commit of Theseus's own did, in plain words, by the names that its pages had then. `None`:
/// its subject is someone's own.
fn told(c: &Commit, lang: Lang) -> Option<String> {
    let said = c.subject.strip_prefix("canon: ")?;
    if let Some(day) = said.strip_prefix("seal logbook ") {
        return Some(lang.pages.did_close(&day));
    }
    let title = |path: &str| {
        c.titles
            .get(path)
            .cloned()
            .unwrap_or_else(|| path.to_owned())
    };
    // what was done to several pages in a row is said once
    let mut done: Vec<(&str, String)> = Vec::new();
    let (all, taken_back) = match said.strip_prefix("withdraw the verification of ") {
        Some(all) => (all, true),
        None => (said, false),
    };
    for one in all.split(", ") {
        let (verb, what) = match taken_back {
            true => ("withdraw", one),
            false => one
                .split_once(' ')
                .filter(|(_, what)| what.ends_with(".md"))?,
        };
        let name = format!("“{}”", title(what));
        match done.last_mut() {
            Some((last, names)) if *last == verb => names.push_str(&format!(", {name}")),
            _ => done.push((verb, name)),
        }
    }
    let t = &lang.pages;
    let mut out = String::new();
    for (verb, names) in &done {
        let next = match *verb {
            "creation" => t.did_add(names),
            "update" => t.did_change(names),
            "deprecation" => t.did_retire(names),
            "verify" => t.did_confirm(names),
            "withdraw" => t.did_withdraw(names),
            "restore" => t.did_restore(names),
            "keep" => t.did_keep(names),
            _ => return None,
        };
        out = match out.is_empty() {
            true => next,
            false => t.then(&out, &next),
        };
    }
    Some(out)
}

/// The pages that `c` changed, by the names they have now, as many as fit into `room`.
fn pages_of(c: &Commit, now: &Bundle, room: usize, lang: Lang) -> String {
    // the page and the index follow every change; what they follow says more
    let kept = |p: &&String| !p.ends_with("log.md") && !p.ends_with("index.md");
    let mut paths: Vec<&String> = c.paths.iter().filter(kept).collect();
    if paths.is_empty() {
        paths = c.paths.iter().collect();
    }
    let mut out = String::new();
    for (i, path) in paths.iter().enumerate() {
        let name = clean(now.read(path).map_or(path.as_str(), why::title));
        let rest = paths.len() - i;
        let next = match i {
            0 => name,
            _ => format!("{out}, {name}"),
        };
        let more = if rest > 1 { 10 } else { 0 };
        if i > 0 && width(&next) + more > room {
            out.push_str(&lang.pages.more(&rest));
            break;
        }
        out = next;
    }
    fit(&out, room)
}

/// A change of the World as the Log shows it among the logbook's entries: set off by `±` and its
/// name, and whose it was, which takes `cursor` as an entry's citation would.
pub(super) fn change_rows(
    change: &Change,
    now: &Bundle,
    cursor: Option<Style>,
    w: usize,
    s: Sty,
) -> Vec<Line<'static>> {
    let c = &change.commit;
    let time = span(
        format!("{}  ", change.time()),
        if cursor.is_some() { s.bold } else { s.dim },
    );
    let lead = [span("±", s.bold), time];
    let text = match told(c, s.lang) {
        Some(done) => vec![(clean(&done), s.base)],
        None => {
            let own = c.subject.strip_prefix("canon: ").unwrap_or(&c.subject);
            vec![("World ".to_owned(), s.bold), (clean(own), s.base)]
        }
    };
    let mut out = flow(&text, &lead, &[span(" ".repeat(8), s.base)], w);
    let author = clean(&c.author);
    let (files, by) = match told(c, s.lang) {
        // the pages are named already
        Some(_) => (s.lang.pages.by(&author), String::new()),
        None => {
            let by = format!("  — {author}");
            let room = w.saturating_sub(8 + width(&by));
            (pages_of(c, now, room, s.lang), by)
        }
    };
    // the commit is named on the page this opens
    let mut named = s.dim;
    if let Some(cursor) = cursor {
        named = named.patch(cursor);
    }
    out.push(Line::from(vec![
        span(" ".repeat(8), s.base),
        span(files, named),
        span(by, s.dim),
    ]));
    out
}

/// Work that ended, as the Log shows it among the logbook's entries: how, by its title, and its
/// result in one line. Enter opens it.
pub(super) fn ended_rows(
    t: &Task,
    ended: &Ended,
    chosen: bool,
    w: usize,
    s: Sty,
) -> Vec<Line<'static>> {
    let (said, title) = (&s.lang.pages, clean(t.called(s.lang)));
    let title = match t.status {
        _ if t.was_stopped() => said.you_stopped(&title),
        TaskStatus::Partial => said.in_part(&title),
        TaskStatus::Blocked => said.blocked(&title),
        TaskStatus::Failed => said.failed(&title),
        _ => said.finished(&title),
    };
    let time = format!("{}  ", when::clock(&ended.at));
    let time = span(time, if chosen { s.bold } else { s.dim });
    let pad = || span(" ".repeat(8), s.base);
    let lead = [span(" ", s.base), time];
    let mut out = flow(&[(title, s.base)], &lead, &[pad()], w);
    let said = match &ended.said {
        Some(said) => md::flat(said.is(s.lang)),
        None if t.was_stopped() => s.lang.story.what_it_did.into(),
        None => String::new(),
    };
    out.push(Line::from(vec![
        pad(),
        span(fit(&said, w.saturating_sub(8)), s.dim),
    ]));
    out
}

impl Tui {
    /// The keys of the page being read, if one is.
    pub(super) fn sheet_keys(&self) -> Option<Vec<(String, String)>> {
        let sheet = self.sheet()?;
        if let Page::Work(task) = sheet.page {
            return Some(self.session_keys(task));
        }
        let longer = sheet.rows > sheet.height;
        let mut out = pairs(&[("Esc", self.lang.keys.back)]);
        out.extend(match &sheet.page {
            Page::History {
                commits: Loaded::Ready(c),
                ..
            } if c.list.len() == 1 => pairs(&[("Enter", self.lang.keys.what_changed)]),
            Page::History {
                commits: Loaded::Ready(c),
                ..
            } if !c.list.is_empty() => pairs(&[
                ("↑↓", self.lang.keys.choose),
                ("Enter", self.lang.keys.what_changed),
            ]),
            _ if longer => pairs(&[("↑↓ PgUp PgDn", self.lang.keys.scroll)]),
            _ => Vec::new(),
        });
        if let Page::Concept { id, rel } = &sheet.page {
            if rel.is_some() {
                let mut out = pairs(&[
                    ("Enter", self.lang.keys.open),
                    ("←→", self.lang.keys.choose),
                    ("Esc", self.lang.keys.leave_it),
                ]);
                if self.relations(id).len() < 2 {
                    out.remove(1);
                }
                return Some(out);
            }
            if !self.relations(id).is_empty() {
                out.extend(pairs(&[("→", self.lang.keys.goes_with)]));
            }
        }
        Some(out)
    }

    /// What `work` was split into, each part by name with what it does or waits for.
    fn part_rows(&self, work: TaskId, w: usize, s: Sty) -> Vec<Line<'static>> {
        let parts = self.parts_of(work);
        if parts.is_empty() {
            return Vec::new();
        }
        let mut out = vec![Line::from(span(self.lang.pages.its_parts, s.bold))];
        for part in parts {
            let title = (self.snap.task(part.task)).map_or("", |t| t.called(self.lang));
            let lead = " ".repeat((part.depth * 2).min(w / 3));
            out.extend(flow(
                &[
                    (clean(title), s.base),
                    (format!(" · {}", part.state), s.dim),
                ],
                &[span(format!("{lead}{} ", part.glyph), s.base)],
                &[span(format!("{lead}  "), s.base)],
                w,
            ));
        }
        out.push(Line::default());
        out
    }

    /// The page being read, over the whole view.
    pub(super) fn sheet_view(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        // over the box, whatever room the views have
        let col = Rect {
            y: area.y,
            height: area.height,
            ..chat::column(buf.area)
        };
        let w = usize::from(col.width);
        let mark = self.at(s);
        let Some(sheet) = self.sheet() else { return };
        let (head, rows) = match &sheet.page {
            // drawn in `ui/session.rs` and `ui/behind.rs`
            Page::Work(_) | Page::Talk(_) => return,
            Page::Report { title, text, .. } => {
                let head = vec![Line::from(span(self.lang.keys.other_result, s.dim))];
                let mut rows = flow(&[(clean(title), s.bold)], &[], &[], w);
                rows.push(Line::default());
                for line in text.lines() {
                    rows.extend(flow(&[(clean(line), s.base)], &[], &[], w));
                }
                (head, plain(rows))
            }
            Page::Concept { id, rel } => self.concept_page(id, *rel, w, s),
            Page::History { id, commits, at } => {
                let c = self.bundle.read(id.as_str());
                let title = c.map_or(id.as_str(), why::title);
                let head = vec![
                    Line::from(span(self.lang.pages.history_of(&title), s.bold)),
                    Line::from(span(id.to_string(), s.dim)),
                ];
                (head, self.commit_rows(id, commits, *at, w, s))
            }
            Page::Diff { commit, of, text } => {
                let about = match of {
                    Some(id) => self.lang.pages.changed_in(&id),
                    None => self.lang.pages.changed_in_world.into(),
                };
                let about = format!(
                    "{} · {} · {} · {about}",
                    abbrev(&commit.hash),
                    when(commit),
                    clean(&commit.author)
                );
                let said = told(commit, self.lang).unwrap_or_else(|| commit.subject.clone());
                let mut head = flow(&[(clean(&said), s.bold)], &[], &[], w);
                head.truncate(3);
                head.push(Line::from(span(about, s.dim)));
                let rows = match text {
                    Loaded::Reading => waits(self.lang.pages.reading_change, s),
                    Loaded::Failed(e) => fails(e, w, s),
                    Loaded::Ready(d) => {
                        let mut rows = diff_rows(&d.text, w, s);
                        if d.cut {
                            let whole = format!("git show {}", abbrev(&commit.hash));
                            let said = self.lang.pages.cut_here(&whole);
                            rows.push(Line::default());
                            rows.push(Line::from(span(said, s.dim)));
                        }
                        plain(rows)
                    }
                };
                (head, rows)
            }
            Page::Why(cite) => {
                let conn = self.reader.conn();
                let about = story::subject(conn, cite, self.lang);
                let mut head = flow(&[(clean(&about), s.bold)], &[], &[], w);
                head.truncate(3);
                head.push(Line::from(span(self.lang.pages.why(&cite), s.dim)));
                let mut rows = match cite {
                    Cite::Task(task) => self.part_rows(*task, w, s),
                    _ => Vec::new(),
                };
                let then = |c: &str| self.git.world(c);
                let worlds = self.worlds(&then);
                rows.extend(why_rows(
                    &why::chain(conn, worlds, cite, self.lang),
                    "",
                    w,
                    s,
                ));
                if let Cite::Task(task) = cite {
                    rows.push(Line::default());
                    let who = self.away(*task).map(|who| self.lang.card.who_does(&who));
                    rows.extend(who.map(|who| Line::from(span(fit(&who, w), s.dim))));
                    rows.extend(self.ran_for(*task, w, s));
                }
                (head, plain(rows))
            }
            Page::Changes { task, seen } => {
                let title = (self.snap.task(*task)).map_or("", |t| t.called(self.lang));
                let mut head = flow(&[(clean(title), s.bold)], &[], &[], w);
                head.truncate(3);
                head.push(Line::from(span(self.lang.pages.what_changed, s.dim)));
                (head, plain(changed_rows(seen, w, s)))
            }
            Page::Lineage { plank, text } => {
                let head = vec![Line::from(span(self.lang.pages.why_of(&plank), s.bold))];
                let rows = text.is(self.lang).lines().flat_map(|l| {
                    let l = clean(l);
                    let (lead, text) = l.split_at(l.len() - l.trim_start().len());
                    let hang = " ".repeat((lead.len() + 2).min(w / 3));
                    let style = if text.starts_with('◀') {
                        s.bold
                    } else {
                        s.base
                    };
                    let lead = span(lead.to_owned(), s.base);
                    flow(
                        &[(text.to_owned(), style)],
                        &[lead],
                        &[span(hang, s.base)],
                        w,
                    )
                });
                (head, plain(rows.collect()))
            }
        };
        for (i, line) in head.iter().enumerate() {
            put(buf, col, i as u16, line);
        }
        let top = (head.len() as u16 + 1).min(col.height);
        let under = Rect {
            y: col.y + top,
            height: col.height - top,
            ..col
        };
        let Some(sheet) = self.sheet_mut() else {
            return;
        };
        sheet.rows = rows.len();
        sheet.height = usize::from(under.height);
        let last = sheet.rows.saturating_sub(sheet.height);
        // a list keeps its cursor on screen; a text stays where it was scrolled to
        if let Some(at) = rows.iter().position(|(_, m)| *m) {
            let low = (at + 2).saturating_sub(sheet.height);
            sheet.top = sheet.top.clamp(low, at.max(low));
        }
        sheet.top = sheet.top.min(last);
        let from = sheet.top;
        // the last row says how much is left, and is text again at the end
        let shown = sheet.height - usize::from(from < last && sheet.height > 1);
        for (i, (line, marked)) in rows.iter().skip(from).take(shown).enumerate() {
            put(buf, under, i as u16, line);
            if *marked {
                let row = Rect {
                    y: under.y + i as u16,
                    height: 1,
                    ..under
                };
                buf.set_style(row, mark);
            }
        }
        if from < last {
            let more = rows.len() - from - shown;
            let more = Line::from(span(format!(" {} ", self.lang.view.below(&more)), s.dim));
            let mw = more.width() as u16;
            let x = col.x + col.width.saturating_sub(mw);
            buf.set_line(x, area.y + area.height - 1, &more, mw);
        }
    }

    /// A concept, whole: what it is, how far it is when it is a goal, and its text.
    fn concept_page(
        &self,
        id: &str,
        rel: Option<usize>,
        w: usize,
        s: Sty,
    ) -> (Vec<Line<'static>>, Vec<Row>) {
        let Some(c) = self.bundle.read(id) else {
            let said = self.lang.pages.gone(&id);
            return (vec![Line::from(span(said, s.base))], Vec::new());
        };
        let about = format!(
            "{} · {} · {} · {}",
            why::kind(c),
            goal_stands(c, self.lang).unwrap_or_else(|| concept_status(c, self.lang).into()),
            verified(c, self.lang),
            c.id
        );
        let head = vec![
            Line::from(span(why::title(c).to_owned(), s.bold)),
            Line::from(span(about, s.dim)),
        ];
        let mut rows = Vec::new();
        if let Some(note) = self.rule_note(c) {
            rows.extend(
                wrap(&note, w)
                    .into_iter()
                    .map(|l| Line::from(span(l, s.base))),
            );
            rows.push(Line::default());
        }
        if let Some(d) = &c.description {
            rows.extend(md::page(d, w, s));
            rows.push(Line::default());
        }
        let standing = standing(c, w, s);
        if !standing.is_empty() {
            rows.extend(standing);
            rows.push(Line::default());
        }
        // only a goal has to lead to what the project is for; for anything else no way is no alarm
        let reaches = |w: theseus_canon::Why| w.end == theseus_canon::ThreadEnd::Vision;
        if !c.is_vision() && (c.is_type("Goal") || self.bundle.why(id).is_some_and(reaches)) {
            rows.push(Line::from(span(self.lang.pages.what_for, s.dim)));
            rows.extend(why_rows(
                &why::concept(&self.bundle, &self.kept.weighed.rules, id, self.lang),
                "  ",
                w,
                s,
            ));
            rows.push(Line::default());
        }
        let text = concept_text(c, w, s);
        if text.is_empty() {
            rows.push(Line::from(span(self.lang.pages.nothing_more, s.dim)));
        }
        rows.extend(text);
        let mut rows = plain(rows);
        let with = self.relations(id);
        if !with.is_empty() {
            rows.push((Line::default(), false));
            rows.push((Line::from(span(self.lang.pages.goes_with, s.dim)), false));
        }
        for (i, (kind, other, outgoing)) in with.iter().enumerate() {
            let arrow = if *outgoing { "→" } else { "←" };
            let mut line = vec![span(format!("  {arrow} {kind:<13} "), s.dim)];
            match self.bundle.read(other) {
                Some(t) => {
                    line.push(span(format!("{} ", why::kind(t)), s.dim));
                    line.push(span(why::title(t).to_owned(), s.base));
                }
                None => line.push(span(self.lang.pages.missing(&other), s.red)),
            }
            rows.push((clip(line, w), rel == Some(i)));
        }
        (head, rows)
    }

    fn commit_rows(
        &self,
        id: &ConceptId,
        commits: &Loaded<Commits>,
        at: usize,
        w: usize,
        s: Sty,
    ) -> Vec<Row> {
        let commits = match commits {
            Loaded::Reading => return waits(self.lang.pages.reading_history, s),
            Loaded::Failed(e) => return fails(e, w, s),
            Loaded::Ready(c) => c,
        };
        if commits.list.is_empty() {
            let said = if commits.more {
                self.lang.pages.too_slow.to_owned()
            } else if self.bundle.contains_file(id.as_str()) {
                self.lang.pages.no_commit(&id)
            } else {
                self.lang.pages.never(&id)
            };
            return plain(flow(&[(said, s.base)], &[], &[], w));
        }
        let by = commits.list.iter().map(|c| width(&c.author)).max();
        let by = by.unwrap_or(0).min(18);
        let mut rows: Vec<Row> = commits
            .list
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut line = vec![
                    span(format!("{}  ", when(c)), s.dim),
                    span(format!("{}  ", cell(&clean(&c.author), by)), s.dim),
                    span(
                        clean(&told(c, self.lang).unwrap_or_else(|| c.subject.clone())),
                        s.base,
                    ),
                ];
                if let Some(was) = c.paths.last().filter(|p| *p != id.as_str()) {
                    line.push(span(self.lang.pages.as_was(&was), s.dim));
                }
                (Line::from(line), i == at)
            })
            .collect();
        if commits.more {
            let said = Line::from(span(self.lang.pages.older, s.dim));
            rows.push((said, false));
        }
        rows
    }
}

/// A concept's text, without a first heading that only repeats its title.
pub(super) fn concept_text(c: &Concept, w: usize, s: Sty) -> Vec<Line<'static>> {
    let body = c.body().trim_start();
    let (first, rest) = body.split_once('\n').unwrap_or((body, ""));
    let repeats = first.strip_prefix("# ").map(str::trim) == Some(why::title(c));
    md::page(if repeats { rest } else { body }.trim(), w, s)
}

fn waits(text: &'static str, s: Sty) -> Vec<Row> {
    plain(vec![Line::from(span(text, s.dim))])
}

fn fails(why: &str, w: usize, s: Sty) -> Vec<Row> {
    plain(flow(&[(clean(why), s.red)], &[], &[], w))
}

/// A file a diff is about to show: its name, and what happened to it as a whole.
struct File {
    name: String,
    note: String,
}

impl File {
    fn draw(self, w: usize, s: Sty, out: &mut Vec<Line<'static>>) {
        if !out.is_empty() {
            out.push(Line::default());
        }
        let note = if self.note.is_empty() {
            self.note
        } else {
            format!(" · {}", self.note)
        };
        let used = width(&self.name) + width(&note) + 1;
        out.push(Line::from(vec![
            span(self.name, s.bold),
            span(note, s.dim),
            span(format!(" {}", "─".repeat(w.saturating_sub(used))), s.dim),
        ]));
    }
}

/// A line of a diff on as many rows as it takes: what comes is ink, what goes is struck out.
fn diff_row(sign: Option<char>, body: &str, w: usize, s: Sty, out: &mut Vec<Line<'static>>) {
    let (sign, style) = match sign {
        Some('+') => ("+ ", s.base),
        Some('-') => ("- ", s.dim.add_modifier(Modifier::CROSSED_OUT)),
        _ => ("  ", s.dim),
    };
    let lead = if sign == "+ " { s.bold } else { style };
    let body = clean(body);
    if body.starts_with(' ') {
        // indented: code, or a list whose shape matters
        for (i, part) in chop(&body, w.saturating_sub(2).max(2))
            .into_iter()
            .enumerate()
        {
            let sign = if i == 0 { sign } else { "  " };
            out.push(Line::from(vec![span(sign, lead), span(part, style)]));
        }
    } else {
        let rest = [span("  ", style)];
        out.extend(flow(&[(body, style)], &[span(sign, lead)], &rest, w));
    }
}

/// The page of what work changed: each file with its lines, then what nobody saw.
fn changed_rows(seen: &Seen, w: usize, s: Sty) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for f in &seen.files {
        let file = File {
            name: clean(&f.path),
            note: f.note.is(s.lang).to_owned(),
        };
        file.draw(w, s, &mut out);
        for part in &f.parts {
            match part {
                Part::Said(text) => {
                    out.extend(flow(&[(text.is(s.lang).to_owned(), s.dim)], &[], &[], w));
                }
                Part::Line(sign, body) => diff_row(Some(*sign), body, w, s, &mut out),
            }
        }
    }
    for (head, text, names) in &seen.unseen {
        if !out.is_empty() {
            out.push(Line::default());
        }
        out.extend(flow(&[(head.is(s.lang).to_owned(), s.bold)], &[], &[], w));
        out.extend(names.iter().flat_map(|n| {
            let lead = [span("  ", s.base)];
            flow(&[(clean(n.is(s.lang)), s.base)], &lead, &lead, w)
        }));
        out.extend(flow(&[(text.is(s.lang).to_owned(), s.dim)], &[], &[], w));
    }
    out
}

/// `git show`'s output for reading: each file under its name, git's own bookkeeping left out.
fn diff_rows(text: &str, w: usize, s: Sty) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    // set between a file's `diff` line and its first hunk
    let mut file: Option<File> = None;
    for line in text.lines() {
        let names = line
            .strip_prefix("diff --git ")
            .or_else(|| line.strip_prefix("diff --cc "));
        if let Some(names) = names {
            if let Some(f) = file.take() {
                f.draw(w, s, &mut out);
            }
            let name = names.rsplit_once(" b/").map_or(names, |(_, new)| new);
            file = Some(File {
                name: clean(name),
                note: String::new(),
            });
            continue;
        }
        let hunk = line.strip_prefix("@@");
        if hunk.is_none()
            && let Some(f) = &mut file
        {
            if line.starts_with("new file") {
                f.note = s.lang.pages.new.into();
            } else if line.starts_with("deleted file") {
                f.note = s.lang.pages.removed.into();
            } else if let Some(old) = line.strip_prefix("rename from ") {
                f.note = s.lang.pages.was(&clean(old));
            } else if line.starts_with("Binary files") {
                f.note = s.lang.pages.binary(&f.note).trim().to_owned();
            }
            continue;
        }
        if let Some(hunk) = hunk {
            match file.take() {
                Some(f) => f.draw(w, s, &mut out),
                None => out.push(Line::from(span("⋯", s.dim))),
            }
            // the section the hunk is in, when git found one
            let section = hunk.trim_start_matches('@').split_once("@@");
            let section = section.map_or("", |(_, text)| text.trim());
            if !section.is_empty() {
                let section = fit(&clean(section), w.saturating_sub(2));
                out.push(Line::from(span(format!("  {section}"), s.dim)));
            }
            continue;
        }
        let sign = line.chars().next();
        if sign != Some('\\') {
            diff_row(sign, line.get(1..).unwrap_or(""), w, s, &mut out);
        }
    }
    if let Some(f) = file {
        f.draw(w, s, &mut out);
    }
    if out.is_empty() {
        out.push(Line::from(span(s.lang.pages.nothing_here, s.dim)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::{ColorMode, Palette};

    #[test]
    fn numbers_read_as_people_write_them() {
        let read = [3.0, 1200.0, 1_234_567.5, 0.25, -4.0].map(number);
        assert_eq!(read, ["3", "1,200", "1,234,567.5", "0.25", "-4"]);
    }

    #[test]
    fn a_diff_shows_files_and_lines_without_gits_bookkeeping() {
        let s = Sty::new(Ink::new(Palette::default(), ColorMode::TrueColor), Lang::En);
        let text = "diff --git a/old.md b/new.md\nsimilarity index 90%\nrename from old.md\nrename to new.md\nindex 1..2 100644\n--- a/old.md\n+++ b/new.md\n@@ -1,3 +1,3 @@ Section\n same\n-gone\n+come\n@@ -9 +9 @@\n--- a rule\n+    indented\n\\ No newline at end of file\ndiff --git a/x.png b/x.png\nnew file mode 100644\nBinary files /dev/null and b/x.png differ\n";
        let rows = diff_rows(text, 24, s);
        let said: Vec<String> = rows.iter().map(ToString::to_string).collect();
        assert_eq!(
            said,
            [
                "new.md · was old.md ────",
                "  Section",
                "  same",
                "- gone",
                "+ come",
                "⋯",
                "- -- a rule",
                "+     indented",
                "",
                "x.png · new binary ─────",
            ]
        );
        assert_eq!(rows[4].spans[0].style, s.bold);
        assert_eq!(rows[4].spans[1].style, s.base);
        let gone = rows[3].spans[1].style;
        assert_eq!(gone, s.dim.add_modifier(Modifier::CROSSED_OUT));
    }
}
