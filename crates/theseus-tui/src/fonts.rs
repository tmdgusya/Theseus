//! The line about fonts under the box of the opening screen. A terminal may have none for some
//! of what the bridge shows; the engine finds that out ([`Bridge::fonts`](crate::Bridge::fonts))
//! and this offers to mend it, once, in the place of the last example, so that nothing moves.

use ratatui::crossterm::event::KeyCode;

use crate::Reply;
use crate::app::{Tui, View};

/// What the engine has to say about fonts on the opening screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fonts {
    /// Something is missing. `short` is for a narrow terminal, and `yes` is what picking it does;
    /// beside it stands “Not now”.
    Offer {
        text: String,
        short: String,
        yes: String,
    },
    /// It is being seen to.
    Busy(String),
    /// It was seen to, and how it went.
    Over(Reply),
}

/// Rows under the box: the examples, and this line among them.
pub(crate) const ROWS: usize = 3;

#[derive(Default)]
pub(crate) struct FontLine {
    pub said: Option<Fonts>,
    /// The cursor on it stands on “Not now”.
    pub no: bool,
    /// How many rows it took when it was last drawn.
    pub rows: usize,
}

impl Tui {
    /// The cursor is on the offer.
    pub(crate) fn on_fonts(&self) -> bool {
        self.example == Some(ROWS - 1) && matches!(self.fonts.said, Some(Fonts::Offer { .. }))
    }

    /// How many rows under the box can be picked.
    pub(crate) fn home_rows(&self) -> usize {
        match self.fonts.said {
            None | Some(Fonts::Offer { .. }) => ROWS,
            Some(_) => ROWS.saturating_sub(self.fonts.rows.max(1)),
        }
    }

    /// Asks the engine what there is to say. What came of installing is told in the conversation
    /// when the opening screen is gone.
    pub(crate) fn hear_fonts(&mut self) {
        let now = self.bridge.fonts();
        // never swap the row under the cursor
        let held = self.fonts.said.is_none() && self.example == Some(ROWS - 1);
        if now == self.fonts.said || held {
            return;
        }
        if let (Some(Fonts::Busy(_)), Some(Fonts::Over(came))) = (&self.fonts.said, &now)
            && !self.at_home()
        {
            self.hear(came.clone());
            self.unread |= self.view != View::Chat;
        }
        self.fonts = FontLine {
            said: now,
            ..FontLine::default()
        };
        self.example = self.example.filter(|i| *i < self.home_rows());
        self.dirty = true;
    }

    /// A key while the cursor is on the offer. `false`: it means what it always does.
    pub(crate) fn font_key(&mut self, key: KeyCode) -> bool {
        if !self.on_fonts() {
            return false;
        }
        match key {
            KeyCode::Left | KeyCode::Right => self.fonts.no = key == KeyCode::Right,
            KeyCode::Enter => {
                let yes = !self.fonts.no;
                self.example = None;
                match self.bridge.pick_fonts(yes) {
                    Ok(said) if said.is_empty() => {}
                    Ok(said) => self.hear(Ok(said)),
                    Err(why) => self.notice = Some((why, false)),
                }
                self.hear_fonts();
            }
            _ => return false,
        }
        true
    }
}
