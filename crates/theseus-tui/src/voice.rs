//! An answer as it flows onto the screen. A model sends its words in lumps, two now and twenty in
//! a tenth of a second, and shown as they come they jerk. So each lump has a time by which all of
//! it is there, a little longer than the longest pause between two lumps of late, and the text goes
//! at the slowest steady speed that keeps to that: it does not stop before the next lump comes.
//! Nothing is held back for longer than [`MOST`], and what is shown is always how the answer
//! really begins.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use unicode_width::UnicodeWidthChar;

use crate::Speaking;

/// The least and the most time a lump takes to flow in.
const LEAST: Duration = Duration::from_millis(16);
const MOST: Duration = Duration::from_millis(100);
/// From here on a pause is the model at a loss for words, and not how it sends them.
const THINKS: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(crate) struct Voice {
    /// All that was said so far.
    pub heard: Option<Speaking>,
    /// How many bytes were on screen when the last lump came, and when that was.
    from: Option<(usize, Instant)>,
    /// The lumps on their way: up to which byte, and by when.
    due: VecDeque<(usize, Instant)>,
    /// The longest pause between two lumps of late.
    pause: Duration,
}

impl Voice {
    /// `heard` is what was said by `now`, of which `shown` bytes are on screen.
    pub fn hear(&mut self, heard: Speaking, shown: usize, now: Instant) {
        let grew = |old: &Speaking| old.text.len() < heard.text.len();
        if self.heard.as_ref().is_none_or(grew) {
            if let Some((_, last)) = self.from {
                let pause = now.saturating_duration_since(last);
                // a long one is remembered for a second or so
                self.pause = self.pause * 49 / 50;
                if pause < THINKS {
                    self.pause = self.pause.max(pause.min(MOST));
                }
            }
            let holds = (self.pause * 11 / 10 + LEAST / 2).clamp(LEAST, MOST);
            self.due.retain(|(upto, _)| *upto > shown);
            self.due.push_back((heard.text.len(), now + holds));
            self.from = Some((shown, now));
        }
        self.heard = Some(heard);
    }

    /// How many bytes are due at `now`.
    fn due_by(&self, now: Instant) -> usize {
        let Some((mut at, mut then)) = self.from else {
            return usize::MAX;
        };
        loop {
            // the lump that wants the text to go fastest sets the speed until it is there
            let speed = |(upto, by): &(usize, Instant)| {
                let time = by.saturating_duration_since(then).as_secs_f64();
                (upto - at) as f64 / time.max(f64::EPSILON)
            };
            let left = self.due.iter().filter(|(upto, _)| *upto > at);
            let Some(&(upto, by)) = left.max_by(|a, b| speed(a).total_cmp(&speed(b))) else {
                return at;
            };
            if now < by {
                let part = now.saturating_duration_since(then).as_secs_f64()
                    / (by - then).as_secs_f64().max(f64::EPSILON);
                return at + ((upto - at) as f64 * part) as usize;
            }
            (at, then) = (upto, then.max(by));
        }
    }

    /// How many bytes of it are on screen at `now`.
    pub fn upto(&self, now: Instant) -> usize {
        let Some(heard) = &self.heard else {
            return 0;
        };
        let text = &heard.text;
        let at = self.due_by(now).min(text.len());
        if at == text.len() {
            return at;
        }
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

    /// A model sends `sizes` of letters after `gaps` of ms, over and over, and the screen is drawn
    /// 120 times a second. When the text grew and by how much, once it has begun to flow, and the
    /// longest that something waited.
    fn plays(sizes: &[usize], gaps: &[u64]) -> (Vec<(Duration, usize)>, Duration) {
        let ms = Duration::from_millis;
        let words = "word ".repeat(4000);
        let begun = Instant::now();
        let (mut sent, mut all, mut at) = (Vec::new(), 0, ms(0));
        while at < ms(4000) {
            all += sizes[sent.len() % sizes.len()];
            sent.push((at, all));
            at += ms(gaps[sent.len() % gaps.len()]);
        }
        let end = sent[sent.len() - 1].0;
        let mut voice = Voice::default();
        let (mut shown, mut steps, mut waited) = (0, Vec::new(), ms(0));
        let mut coming = sent.iter().peekable();
        let mut due = sent.iter().peekable();
        for frame in 0..600u32 {
            let now = Duration::from_secs(1) / 120 * frame;
            while let Some((_, upto)) = coming.next_if(|(at, _)| *at <= now) {
                voice.hear(said(&words[..*upto]), shown, begun + now);
            }
            let to = voice.upto(begun + now);
            assert!(to >= shown, "what was shown stays");
            if to > shown && now > ms(1000) && now < end {
                steps.push((now, to - shown));
            }
            shown = to;
            while let Some((at, _)) = due.next_if(|(_, upto)| *upto <= shown) {
                waited = waited.max(now.saturating_sub(*at));
            }
        }
        assert!(due.next().is_none(), "all of it is there in the end");
        (steps, waited)
    }

    #[test]
    fn the_text_never_stops_between_lumps_and_nothing_is_held_back_for_long() {
        // as the harness plays a provider, one that is quick, one that is slow, and an even one
        let models: [(&[usize], &[u64]); 4] = [
            (&[24], &[20, 5, 60, 10, 90, 15]),
            (&[4, 7, 60], &[15, 15, 40]),
            (&[8, 12], &[90, 30, 75]),
            (&[30], &[60]),
        ];
        for (sizes, gaps) in models {
            let (steps, waited) = plays(sizes, gaps);
            let apart = steps.windows(2).map(|s| s[1].0 - s[0].0).max().unwrap();
            let slow = sizes.iter().sum::<usize>() * 1000 / sizes.len()
                < gaps.iter().sum::<u64>() as usize * 200 / gaps.len();
            let most = Duration::from_millis(if slow { 42 } else { 26 });
            assert!(apart <= most, "{gaps:?}: it stopped for {apart:?}");
            let mut by: Vec<_> = steps.iter().map(|s| s.1).collect();
            by.sort_unstable();
            let (middle, most) = (by[by.len() / 2], by[by.len() - 1]);
            assert!(
                most <= middle * 4 + 2,
                "{gaps:?}: {most} at once, not {middle}"
            );
            // it is heard at one frame, and shown whole at another
            assert!(waited <= MOST + Duration::from_millis(17), "{waited:?}");
        }
    }

    #[test]
    fn a_word_that_comes_after_a_pause_does_not_wait_for_the_next() {
        let ms = Duration::from_millis;
        let begun = Instant::now();
        let mut voice = Voice::default();
        voice.hear(said("One."), 0, begun);
        voice.hear(said("One. Two."), 4, begun + ms(3000));
        assert!(voice.upto(begun + ms(3000 + 17)) > 4);
        assert_eq!(voice.upto(begun + ms(3000) + MOST), 9);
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
