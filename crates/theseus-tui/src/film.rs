//! A picture that moves (GIF, WebP, PNG), while it plays. A thread of its own reads it frame by
//! frame and keeps two ahead, so a long one takes no more memory than a short one, and a slow one
//! plays slowly and holds nothing up.

use std::io::BufReader;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::metadata::LoopCount;
use image::{AnimationDecoder, Frames, ImageFormat, ImageReader, RgbaImage};
use ratatui_image::sliced::SlicedProtocol;
use theseus_ledger::files;

/// Times it plays, unless it asks for fewer; then it rests on its first frame.
const TIMES: u32 = 3;
/// It does not begin again once it has played this long, and it ends at `END` in any case.
const LONG: Duration = Duration::from_secs(30);
const END: Duration = Duration::from_secs(120);
/// No frame is shown for less: those in between are left out, and the pace stays.
const FRAME: Duration = Duration::from_millis(100);
/// Frames ready before they are due.
const AHEAD: usize = 2;
/// Frames of more pixels do not play.
const PIXELS: u64 = 4_000_000;

type Drawn = (SlicedProtocol, Duration);

pub(crate) struct Film {
    frames: Receiver<Drawn>,
    now: Option<Rc<SlicedProtocol>>,
    /// When the frame shown has been shown long enough.
    until: Instant,
    over: bool,
}

impl Film {
    /// Plays the file at `path`, each frame drawn by `draw`.
    pub fn play(
        path: &Path,
        draw: impl FnMut(RgbaImage) -> Option<SlicedProtocol> + Send + 'static,
    ) -> Film {
        let (to, frames) = sync_channel(AHEAD);
        let path = path.to_owned();
        let thread = std::thread::Builder::new().name(super::pictures::THREAD.into());
        // without a thread it is over before it begins
        let _ = thread.spawn(move || run(&path, draw, &to));
        Film {
            frames,
            now: None,
            until: Instant::now(),
            over: false,
        }
    }

    /// The frame to show. `None`: it has not begun, or is over.
    pub fn frame(&self) -> Option<&Rc<SlicedProtocol>> {
        self.now.as_ref()
    }

    pub fn over(&self) -> bool {
        self.over
    }

    /// Goes on to the next frame if it is time. `true`: there is something else to show.
    pub fn step(&mut self) -> bool {
        let at = Instant::now();
        if self.over || at < self.until {
            return false;
        }
        match self.frames.try_recv() {
            Ok((picture, lasts)) => {
                // in step with the last one, unless that was late
                let from = match at - self.until < FRAME {
                    true => self.until,
                    false => at,
                };
                self.until = from + lasts;
                self.now = Some(Rc::new(picture));
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                // also when it never began: another may have waited for it to end
                (self.over, self.now) = (true, None);
                true
            }
        }
    }

    /// How long until there may be another frame. `None`: never.
    pub fn due(&self) -> Option<Duration> {
        let left = self.until.saturating_duration_since(Instant::now());
        (!self.over).then(|| left.max(Duration::from_millis(10)))
    }
}

/// Whether the file at `path`, of `pixels`, says it moves. A GIF does not say: it is read to know.
pub(crate) fn moves(path: &Path, pixels: u64) -> bool {
    let moves = || {
        let file = BufReader::new(files::open(path).ok()?);
        let reader = ImageReader::new(file).with_guessed_format().ok()?;
        let format = reader.format()?;
        let file = reader.into_inner();
        Some(match format {
            ImageFormat::Gif => true,
            ImageFormat::Png => PngDecoder::new(file).ok()?.is_apng().ok()?,
            ImageFormat::WebP => WebPDecoder::new(file).ok()?.has_animation(),
            _ => false,
        })
    };
    pixels <= PIXELS && moves().unwrap_or(false)
}

/// The frames of the file at `path`, and how often it wants to be played.
fn read(path: &Path) -> Option<(Frames<'static>, u32)> {
    let file = BufReader::new(files::open(path).ok()?);
    let reader = ImageReader::new(file).with_guessed_format().ok()?;
    let format = reader.format()?;
    let file = reader.into_inner();
    fn both<'a>(decoder: impl AnimationDecoder<'a>) -> (Frames<'a>, u32) {
        let times = match decoder.loop_count() {
            LoopCount::Infinite => u32::MAX,
            LoopCount::Finite(n) => n.get(),
        };
        (decoder.into_frames(), times)
    }
    Some(match format {
        ImageFormat::Gif => both(GifDecoder::new(file).ok()?),
        ImageFormat::Png => both(PngDecoder::new(file).ok()?.apng().ok()?),
        ImageFormat::WebP => both(WebPDecoder::new(file).ok()?),
        _ => return None,
    })
}

/// Reads and draws until it is over or nobody looks any more (`to` is closed).
fn run(
    path: &Path,
    mut draw: impl FnMut(RgbaImage) -> Option<SlicedProtocol>,
    to: &SyncSender<Drawn>,
) -> Option<()> {
    let mut played = Duration::ZERO;
    let mut time = 0;
    loop {
        let (frames, times) = read(path)?;
        let mut one = true;
        let mut held: Option<(RgbaImage, Duration)> = None;
        // what cannot be read ends it there
        for frame in frames.map_while(Result::ok) {
            let lasts = lasts(frame.delay().numer_denom_ms());
            match &mut held {
                Some((_, so_far)) if *so_far < FRAME => {
                    one = false;
                    *so_far += lasts;
                }
                _ => {
                    let next = (frame.into_buffer(), lasts);
                    if let Some((frame, lasts)) = held.replace(next) {
                        one = false;
                        played += lasts;
                        to.send((draw(frame)?, lasts)).ok()?;
                    }
                }
            }
            if played > END {
                return None;
            }
        }
        // one frame is a picture like any other, and it is shown already
        let (frame, lasts) = held.filter(|_| !one)?;
        let lasts = lasts.max(FRAME);
        played += lasts;
        to.send((draw(frame)?, lasts)).ok()?;
        time += 1;
        if time >= times.min(TIMES) || played > LONG {
            return None;
        }
    }
}

/// How long a frame is shown that says it lasts `n / d` milliseconds. None at all, or next to
/// none, means ten a second, as in every browser.
fn lasts((n, d): (u32, u32)) -> Duration {
    match u64::from(n) * 1000 / u64::from(d.max(1)) {
        0..=10_000 => FRAME,
        us => Duration::from_micros(us),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, Rgba};
    use ratatui_image::picker::Picker;

    /// Writes a GIF of 8 × 8 pixels: each frame a grey, and how long it lasts in ms.
    pub(crate) fn gif(path: &Path, frames: &[(u8, u32)], repeat: Repeat) {
        let mut to = GifEncoder::new(std::fs::File::create(path).unwrap());
        to.set_repeat(repeat).unwrap();
        for (grey, ms) in frames {
            let img = RgbaImage::from_pixel(8, 8, Rgba([*grey, *grey, *grey, 255]));
            let delay = Delay::from_numer_denom_ms(*ms, 1);
            let frame = Frame::from_parts(img, 0, 0, delay);
            to.encode_frame(frame).unwrap();
        }
    }

    /// The frames that are shown of such a GIF, and for how long.
    fn shown(frames: &[(u8, u32)], repeat: Repeat) -> Vec<(u8, u64)> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.gif");
        gif(&file, frames, repeat);
        let (to, from) = sync_channel(1000);
        let mut greys = Vec::new();
        let draw = |img: RgbaImage| {
            greys.push(img.get_pixel(0, 0).0[0]);
            SlicedProtocol::new(&Picker::halfblocks(), img.into(), None).ok()
        };
        run(&file, draw, &to);
        drop(to);
        let lasted = from.iter().map(|(_, lasts)| lasts.as_millis() as u64);
        greys.into_iter().zip(lasted).collect()
    }

    #[test]
    fn it_plays_a_few_times_and_ends() {
        let two = [(0, 200), (255, 300)];
        let once = [(0, 200), (255, 300)];
        assert_eq!(shown(&two, Repeat::Infinite), once.repeat(3));
        // as often as it asks for, when that is less
        assert_eq!(shown(&[(0, 200), (255, 300)], Repeat::Finite(1)).len(), 2);
        // a long one is not begun again
        let long = [(0, 20_000), (255, 20_000)];
        assert_eq!(shown(&long, Repeat::Infinite).len(), 2);
        // and one that would hardly end is ended
        let ever: Vec<_> = (0..20).map(|i| (i, 60_000)).collect();
        assert!(shown(&ever, Repeat::Infinite).len() <= 3);
        assert_eq!(
            shown(&[(7, 200)], Repeat::Infinite),
            [],
            "one frame does not move"
        );
    }

    #[test]
    fn it_keeps_its_pace_with_fewer_frames() {
        let fast: Vec<_> = (0..10).map(|i| (i * 20, 40)).collect();
        let once = shown(&fast, Repeat::Finite(1));
        // the last one too is long enough to be seen
        assert_eq!(once.iter().map(|(_, ms)| ms).sum::<u64>(), 460);
        assert!(once.iter().all(|(_, ms)| *ms >= 100), "{once:?}");
        // no time at all is ten a second
        assert_eq!(
            shown(&[(0, 0), (255, 0)], Repeat::Finite(1)),
            [(0, 100), (255, 100)]
        );
    }
}
