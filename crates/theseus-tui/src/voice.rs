//! An answer as it flows onto the screen. A model sends its words in lumps, two now and twenty in
//! a tenth of a second, and shown as they come they jerk. So each lump is laid out over the time
//! until the next one is likely to come. Nothing is held back for longer than [`MOST`], and what
//! is shown is always how the answer really begins.

use std::time::{Duration, Instant};

use unicode_width::UnicodeWidthChar;

use crate::Speaking;

/// The least and the most time a lump takes to flow in.
const LEAST: Duration = Duration::from_millis(16);
const MOST: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct Voice {
    /// All that was said so far.
    pub heard: Option<Speaking>,
    /// The lump that flows in: from which byte and when, and when all of it is there.
    lump: Option<(usize, Instant, Instant)>,
    /// What passes between two lumps, on average.
    gap: Duration,
}

impl Voice {
    /// `heard` is what was said by `now`, of which `shown` bytes are on screen.
    pub fn hear(&mut self, heard: Speaking, shown: usize, now: Instant) {
        let grew = |old: &Speaking| old.text.len() < heard.text.len();
        if self.heard.as_ref().is_none_or(grew) {
            if let Some((_, since, _)) = self.lump {
                let gap = now.saturating_duration_since(since).min(MOST);
                self.gap = (self.gap * 3 + gap) / 4;
            }
            self.lump = Some((shown, now, now + self.gap.clamp(LEAST, MOST)));
        }
        self.heard = Some(heard);
    }

    /// How many bytes of it are on screen at `now`.
    pub fn upto(&self, now: Instant) -> usize {
        let Some(heard) = &self.heard else {
            return 0;
        };
        let text = &heard.text;
        let Some((from, since, until)) = self.lump.filter(|(.., until)| now < *until) else {
            return text.len();
        };
        let part = now.saturating_duration_since(since).as_secs_f64()
            / (until - since).as_secs_f64().max(f64::EPSILON);
        let from = from.min(text.len());
        let at = from + ((text.len() - from) as f64 * part) as usize;
        let at = text.floor_char_boundary(at);
        // a mark goes with the letter it is on
        let marks = text[at..].chars();
        let marks = marks.take_while(|c| *c != '\n' && c.width().unwrap_or(0) == 0);
        at + marks.map(char::len_utf8).sum::<usize>()
    }

    /// A part of what was said is not on screen yet.
    pub fn flows(&self, shown: usize) -> bool {
        self.heard.as_ref().is_some_and(|h| shown < h.text.len())
    }

    pub fn ends(&mut self) {
        *self = Voice::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Speaking {
        Speaking {
            text: text.into(),
            looking: false,
        }
    }

    #[test]
    fn lumps_flow_in_evenly_and_nothing_is_held_back_for_long() {
        let ms = Duration::from_millis;
        let (begun, words) = (Instant::now(), "word ".repeat(200));
        let mut voice = Voice::default();
        let (mut shown, mut steps) = (0, Vec::new());
        // thirty letters every 60 ms, drawn 120 times a second
        for frame in 0..200u32 {
            let now = begun + Duration::from_secs(1) / 120 * frame;
            let came = ((now - begun).as_millis() as usize / 60 + 1) * 30;
            if voice.heard.as_ref().is_none_or(|h| h.text.len() < came) && came <= words.len() {
                voice.hear(said(&words[..came]), shown, now);
            }
            let to = voice.upto(now);
            assert!(to >= shown, "what was shown stays");
            steps.push(to - shown);
            shown = to;
            let old = came.saturating_sub(60).min(words.len());
            assert!(shown >= old, "{shown} of {came}: held back too long");
        }
        let settled = &steps[60..180];
        let most = settled.iter().max().unwrap();
        assert!(*most <= 10, "no lumps: {settled:?}");
        let still = settled.iter().filter(|n| **n == 0).count();
        assert!(still < 20, "no stops: {settled:?}");
        assert_eq!(
            voice.upto(begun + ms(60_000)),
            voice.heard.unwrap().text.len()
        );
    }

    #[test]
    fn a_letter_is_never_cut() {
        let text = "한글 e\u{301} 👩\u{200d}🚀 끝";
        let begun = Instant::now();
        let mut voice = Voice::default();
        voice.hear(said(text), 0, begun);
        for us in (0..17_000).step_by(50) {
            let at = voice.upto(begun + Duration::from_micros(us));
            assert!(text.is_char_boundary(at));
            assert!(!text[at..].starts_with(['\u{301}', '\u{200d}']));
        }
    }
}
