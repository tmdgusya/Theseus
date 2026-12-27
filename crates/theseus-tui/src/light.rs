//! The light that goes over the names of work somebody is on. A frame in which nothing but the
//! light moved sends the letters that look different now, and nothing else: nothing is laid out for it
//! or compared. That is what lets the light move as often as a display shows it, whatever else is on
//! the screen.

use std::time::Duration;

use ratatui::buffer::{Buffer, Cell, CellDiffOption};
use ratatui::layout::Position;
use ratatui::style::{Color, Style};

use crate::app::Tui;
use crate::art;

/// How long the light stays in one place: 120 steps a second. Less often where the terminal takes
/// fewer frames ([`crate::screen::Pace`]); the light is as fast there, in longer steps.
pub(crate) const GLINT: Duration = Duration::from_nanos(1_000_000_000 / STEPS as u64);
const STEPS: u32 = 120;
/// How far the light goes in a second, how far it reaches to each side, how long the name is
/// without it (in columns), and how bright the name is then, between dim and ink.
const SPEED: f64 = 20.0;
const REACH: f64 = 7.0;
const UNLIT: f64 = 8.0;
const FAINT: f64 = 0.25;

/// What of the last frame the light goes over.
#[derive(Default)]
pub(crate) struct Light {
    names: Vec<Lit>,
    /// Where the cursor is in it.
    pub cursor: Option<Position>,
    /// Where letters were sent since that frame. ratatui knows nothing of them.
    sent: Vec<Position>,
}

/// A letter of a name: where it is and how it looks now, and how far into a name of which width.
struct Lit {
    at: Position,
    cell: Cell,
    from: u16,
    whole: u16,
}

/// The most columns that fit into a mark.
const MOST: usize = 0xfff;

/// Marks a letter that is `from` columns into a name `whole` columns wide. Where the letter ends
/// up is known only once the frame is laid out, so the mark travels in the one colour that nothing
/// else uses. [`Tui::light_up`] takes it out again.
pub(crate) fn marked(style: Style, from: usize, whole: usize) -> Style {
    let mark = (from.min(MOST) << 12 | whole.min(MOST)) as u32;
    let [_, a, b, c] = mark.to_be_bytes();
    style.underline_color(Color::Rgb(a, b, c))
}

fn mark(color: Color) -> Option<(u16, u16)> {
    let Color::Rgb(a, b, c) = color else {
        return None;
    };
    let mark = u32::from_be_bytes([0, a, b, c]);
    Some(((mark >> 12) as u16, (mark & MOST as u32) as u16))
}

/// How bright a letter is after `step` steps, from 0 to 1.
fn bright(step: u128, from: u16, whole: u16) -> f64 {
    let round = f64::from(whole) + 2.0 * REACH + UNLIT;
    let at = (step as f64 * SPEED / f64::from(STEPS)) % round;
    let off = (f64::from(from) + REACH - at).abs() / REACH;
    let light = (1.0 + (off.min(1.0) * std::f64::consts::PI).cos()) / 2.0;
    FAINT + (1.0 - FAINT) * light
}

impl Tui {
    /// Finds the marked letters of a frame that was just laid out, and lights them.
    pub(crate) fn light_up(&mut self, buf: &mut Buffer) {
        self.light.names.clear();
        self.light.cursor = None;
        if !self.motion {
            return;
        }
        let ink = self.mode.color(self.palette.ink);
        for i in 0..buf.content.len() {
            let Some((from, whole)) = mark(buf.content[i].underline_color) else {
                continue;
            };
            let at = buf.pos_of(i).into();
            let cell = &mut buf.content[i];
            cell.underline_color = Color::Reset;
            // what was painted over since is no name any more
            if cell.fg == ink {
                cell.fg = self.lit(from, whole);
                let cell = cell.clone();
                self.light.names.push(Lit {
                    at,
                    cell,
                    from,
                    whole,
                });
            }
        }
        self.glint_shown.set(!self.light.names.is_empty());
    }

    /// The colour of a letter in this frame.
    fn lit(&self, from: u16, whole: u16) -> Color {
        let light = bright(self.drawn_glint, from, whole);
        let color = art::mix(self.palette.dim, self.palette.ink, light);
        self.mode.color(color)
    }

    /// The light goes on over the last frame: the letters that look different now.
    pub(crate) fn light_moves(&mut self) -> Vec<(u16, u16, Cell)> {
        self.drawn_glint = self.glint_step();
        let mut names = std::mem::take(&mut self.light.names);
        let mut moved = Vec::new();
        for lit in &mut names {
            let fg = self.lit(lit.from, lit.whole);
            if lit.cell.fg != fg {
                lit.cell.fg = fg;
                moved.push((lit.at.x, lit.at.y, lit.cell.clone()));
                if !self.light.sent.contains(&lit.at) {
                    self.light.sent.push(lit.at);
                }
            }
        }
        self.light.names = names;
        moved
    }

    /// A frame was laid out. Where letters were sent meanwhile the terminal shows something else
    /// than ratatui thinks, so those cells are sent whether they changed or not.
    pub(crate) fn tell_of_light(&mut self, buf: &mut Buffer) {
        for at in self.light.sent.drain(..) {
            // nothing may be sent for the second half of a wide character, nor under a picture
            if let Some(cell) = buf.cell_mut(at)
                && cell.underline_color == Color::Reset
                && cell.diff_option == CellDiffOption::None
            {
                cell.diff_option = CellDiffOption::AlwaysUpdate;
            }
        }
    }
}
