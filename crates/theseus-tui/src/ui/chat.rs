//! The conversation and the box it is typed in. The box is on every screen, in the same column,
//! and always takes letters. A thread runs down the conversation's margin and ends in the box; on
//! the opening screen it comes from the ship. The thread is red there, where the first message
//! is what to do next, and dim once the talk is under way.

use std::time::Instant;

use super::*;
use crate::app::{CAST_OFF, EXAMPLES, OPENING};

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

/// One row of the conversation: what hangs on the thread, and what was said.
pub(super) struct Said {
    pub knot: Span<'static>,
    pub line: Line<'static>,
}

impl Said {
    pub fn new(knot: Span<'static>, line: impl Into<Line<'static>>) -> Said {
        Said {
            knot,
            line: line.into(),
        }
    }
}

impl Tui {
    /// How many rows the box takes, its frame included.
    pub(super) fn box_height(&self, area: Rect) -> u16 {
        let max = usize::from(column(area).width.saturating_sub(6)).max(1);
        let c = &self.console;
        typed(&c.input, c.cursor, max).0.len() as u16 + 2
    }

    /// The opening screen: the ship, a thread from it to the box, a greeting, and what a first
    /// message can be. On a small terminal the ship gives way first. Returns the cursor.
    pub(super) fn home(&mut self, buf: &mut Buffer, area: Rect, s: Sty) -> Position {
        let col = column(area);
        let bh = self.box_height(area);
        let room = area.height - 1;
        // the turn of the thread, the greeting, a box of one row, the examples
        let rest = 2 + 2 + 1 + 3 + 1 + EXAMPLES.len() as u16;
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
            self.thread(buf, (x, y), turn, (col.x, turn + 5), s);
            turn + 2
        } else {
            area.y + room.saturating_sub(rest - 2) / 2
        };
        let text = Rect {
            x: col.x + 3,
            y: greet,
            width: col.width.saturating_sub(4),
            height: 2,
        };
        put(
            buf,
            text,
            0,
            &Line::from(span("I'm Theseus. What shall we work on?", s.bold)),
        );
        let open = self.snap.open_petitions().count();
        let second = if open > 0 {
            Line::from(vec![
                span(format!("⚑ {open} {}", needs(open)), s.red),
                span(" · F4 opens the Deck, where you answer", s.dim),
            ])
        } else {
            Line::from(span(
                if self.is_blank() {
                    "Tell me your first goal. I ask a few short questions, then start."
                } else {
                    "Say what you want done, and I send a crew to do it."
                },
                s.dim,
            ))
        };
        put(buf, text, 1, &second);
        if let Some(wrong) = self.trouble(s) {
            put(buf, Rect { height: 1, ..area }, 0, &wrong);
        }
        let top = greet + 3;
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
        if self.console.input.is_empty() {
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
        let at = self.chat.top.unwrap_or(last).min(last);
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
        }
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

    /// The opening scene, moved up by how far the ship is gone.
    fn sail_off(&self, buf: &mut Buffer, body: Rect, gone: f64) {
        let area = buf.area;
        let rows = SCENE.1.min(self.chat.home_box.saturating_sub(5));
        if rows < SCENE.0 || area.width < 60 {
            return;
        }
        let sky = Rect {
            height: self.chat.home_box - 5,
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

    /// What was said, as rows on the thread. It always ends on a bare stretch of thread, which
    /// joins it to the box.
    fn said(&self, w: usize, s: Sty) -> Vec<Said> {
        let bare = || Said {
            knot: span("│", s.dim),
            line: Line::default(),
        };
        let mut out = Vec::new();
        let since = self.first_goal.as_ref().map(|f| f.since);
        for (i, (who, text)) in self.console.transcript.iter().enumerate() {
            if since == Some(i) {
                out.extend(self.first_goal_told(w, s));
            }
            let (knot, style) = match who {
                Speaker::You => (span("●", s.base), s.bold),
                Speaker::Theseus => (span("│", s.dim), s.base),
                Speaker::Refused => (span("✗", s.red), s.red),
            };
            for (i, part) in wrap(text, w).into_iter().enumerate() {
                out.push(Said {
                    knot: if i == 0 { knot.clone() } else { bare().knot },
                    line: Line::from(span(part, style)),
                });
            }
            out.push(bare());
        }
        if since == Some(self.console.transcript.len()) {
            out.extend(self.first_goal_told(w, s));
        }
        out
    }

    /// The box: a heavy frame, a title that says what it is for, and what is typed. `joined`:
    /// a thread comes down into its corner. Returns the cursor.
    pub(super) fn talk_box(&self, buf: &mut Buffer, area: Rect, joined: bool, s: Sty) -> Position {
        let c = &self.console;
        let w = usize::from(area.width);
        let (title, frame) = match c.prompt {
            Prompt::Say => (" Talk to Theseus ".to_owned(), s.bold),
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
        let panel = |st: Style| st.bg(self.ink().surface);
        let (frame, base, dim) = (panel(frame), panel(s.base), panel(s.dim));
        buf.set_style(area, base);
        for y in area.y..area.y + area.height {
            buf.set_string(area.x, y, " ".repeat(w), base);
        }
        let title = fit(&title, w.saturating_sub(4));
        let corner = if joined { '┢' } else { '┏' };
        let fill = "━".repeat(w.saturating_sub(3 + width(&title)));
        buf.set_string(area.x, area.y, format!("{corner}━{title}{fill}┓"), frame);
        let end = area.y + area.height - 1;
        let foot = "━".repeat(w.saturating_sub(2));
        buf.set_string(area.x, end, format!("┗{foot}┛"), frame);
        for y in area.y + 1..end {
            buf.set_string(area.x, y, "┃", frame);
            buf.set_string(area.x + area.width - 1, y, "┃", frame);
        }
        let act = self.at_home() || c.prompt != Prompt::Say;
        let lead = if act { panel(s.red) } else { base };
        buf.set_string(area.x + 2, area.y + 1, "›", lead);
        let room = w.saturating_sub(6).max(1);
        let (rows, (cy, cx)) = typed(&c.input, c.cursor, room);
        for (i, row) in rows.iter().enumerate() {
            buf.set_stringn(area.x + 4, area.y + 1 + i as u16, row, room, base);
        }
        if c.input.is_empty() {
            let mut hint = match c.prompt {
                Prompt::Say if self.at_home() => "Type here".to_owned(),
                Prompt::Say if self.first_goal_hint().is_some() => {
                    self.first_goal_hint().unwrap_or_default().to_owned()
                }
                Prompt::Say => "Type a message, or / for commands".to_owned(),
                Prompt::Answer(_) => "Type your answer".to_owned(),
                Prompt::Change(_) => "Type the new wording".to_owned(),
                Prompt::Correct(_) => "What should it say?".to_owned(),
            };
            let aside = self.drafts.keys().filter(|p| **p != Prompt::Say).count();
            if aside > 0 && c.prompt == Prompt::Say {
                let what = if aside == 1 { "draft" } else { "drafts" };
                hint.push_str(&format!(" · {aside} {what} set aside"));
            }
            // one column in, so that the cursor does not sit on the first letter
            let room = room.saturating_sub(1);
            buf.set_stringn(area.x + 5, area.y + 1, fit(&hint, room), room, dim);
        }
        self.command_list(buf, area, s);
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
