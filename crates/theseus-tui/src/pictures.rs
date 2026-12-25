//! Pictures an answer shows. A terminal that can draw them gets the picture itself; any other
//! gets it as the opening scene is drawn: a brightness field, in ink, through the same renderer.
//!
//! Of an answer, only files of the project are shown. The bridge only reads, and an address in an answer is
//! not a reason to call on a stranger, so a picture on the web is named and linked instead.
//! What the user sent with a message is drawn from the Ledger: it is what left the machine, and
//! it is there when the file is not.
//!
//! Decoding is slow, so it is done on a thread of its own. How many rows a picture takes is
//! known at once from the file's header, and nothing moves when the picture arrives.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Seek};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime};

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader, Rgba, RgbaImage, imageops};
use ratatui::layout::Size;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::sliced::SlicedProtocol;
use rusqlite::{Connection, OpenFlags};
use theseus_ledger::{Attachment, picture_bytes};

use crate::art::{self, ColorMode, Ink, Palette, Renderer};

/// Most rows a picture takes.
const ROWS: u16 = 20;
/// Most rows of one the user sent, who knows it.
const SENT_ROWS: u16 = 8;
/// Larger files and larger pictures are named, not drawn.
const BYTES: u64 = 64 << 20;
const PIXELS: u64 = 100_000_000;
/// Pictures kept ready, before the ones no longer on screen are let go.
const KEPT: usize = 32;

/// A file as it is now: another one under the same name is another picture.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Print {
    path: PathBuf,
    len: u64,
    changed: Option<SystemTime>,
}

/// Where a picture is read from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Source {
    File(Print),
    /// Sent with a message: the Ledger that keeps it, and its hash there.
    Sent(PathBuf, String),
}

/// How a picture is drawn: its cells, and what it is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Look {
    pub renderer: Renderer,
    pub palette: Palette,
    pub mode: ColorMode,
}

/// Where a picture is, its size in cells and its look.
type Key = (Source, (u16, u16), String);

struct Order {
    key: Key,
    turn: Orientation,
    look: Look,
    /// `None`: in ink.
    picker: Option<Picker>,
}

enum Made {
    Pixels(SlicedProtocol),
    Ink(Vec<Line<'static>>),
}

type Done = (Key, Result<Made, String>);

enum State {
    Waiting,
    Pixels(Rc<SlicedProtocol>),
    Ink(Rc<Vec<Line<'static>>>),
    Failed(String),
}

/// What stands where a picture was asked for.
pub(crate) enum Shown {
    /// It is being read, and will take this many rows.
    Waiting(u16),
    Pixels(Rc<SlicedProtocol>),
    Ink(Rc<Vec<Line<'static>>>),
    /// Why it cannot be shown.
    Not(String),
}

type Head = Result<((u32, u32), Orientation), String>;

pub(crate) struct Pictures {
    /// The folders a picture may be in: the project's, and that of its World.
    within: Vec<PathBuf>,
    /// What the terminal can draw. `None`: nothing, so pictures are drawn in ink.
    picker: Option<Picker>,
    heads: RefCell<HashMap<Print, Head>>,
    /// Each with the frame it was last asked for in.
    made: RefCell<HashMap<Key, (State, u64)>>,
    frame: Cell<u64>,
    orders: RefCell<Option<Sender<Order>>>,
    done: (Sender<Done>, Receiver<Done>),
}

impl Pictures {
    /// Shows pictures of the project Theseus works in, whose World is at `world`.
    pub fn new(world: &Path) -> Pictures {
        // the home folder as a whole is no project (`ship.rs` in the `theseus` crate)
        let home = std::env::var_os("HOME").and_then(|h| Path::new(&h).canonicalize().ok());
        let here = std::env::current_dir().and_then(|d| d.canonicalize()).ok();
        let here = here.filter(|d| Some(d) != home.as_ref() && d.parent().is_some());
        Pictures::within(here.into_iter().chain(world.canonicalize().ok()).collect())
    }

    fn within(within: Vec<PathBuf>) -> Pictures {
        Pictures {
            within,
            picker: None,
            heads: RefCell::default(),
            made: RefCell::default(),
            frame: Cell::new(0),
            orders: RefCell::default(),
            done: channel(),
        }
    }

    /// Draws with what the terminal answered it can do.
    pub fn draw_with(&mut self, picker: Picker) {
        self.picker = (picker.protocol_type() != ProtocolType::Halfblocks).then_some(picker);
    }

    /// Something asked for is still being read.
    pub fn pending(&self) -> bool {
        let made = self.made.borrow();
        made.values().any(|(s, _)| matches!(s, State::Waiting))
    }

    /// Takes in what was read since the last call. `true`: something was.
    pub fn arrived(&self) -> bool {
        let mut any = false;
        for (key, made) in self.done.1.try_iter() {
            any = true;
            let state = match made {
                Ok(Made::Pixels(p)) => State::Pixels(Rc::new(p)),
                Ok(Made::Ink(rows)) => State::Ink(Rc::new(rows)),
                Err(why) => State::Failed(why),
            };
            let mut made = self.made.borrow_mut();
            if let Some(slot) = made.get_mut(&key) {
                slot.0 = state;
            }
        }
        any
    }

    /// A frame begins: what the last ones did not show may be let go.
    pub fn next_frame(&self) {
        let now = self.frame.get() + 1;
        self.frame.set(now);
        let mut made = self.made.borrow_mut();
        if made.len() > KEPT {
            made.retain(|_, (s, used)| *used + 2 > now || matches!(s, State::Waiting));
        }
    }

    /// The picture at `path`, at most `width` columns wide.
    pub fn show(&self, path: &Path, width: u16, look: Look) -> Shown {
        let print = match self.inside(path).and_then(|path| print(&path)) {
            Ok(p) => p,
            Err(why) => return Shown::Not(why),
        };
        let head = self
            .heads
            .borrow_mut()
            .entry(print.clone())
            .or_insert_with(|| head(&Source::File(print.clone())))
            .clone();
        match head {
            Ok((size, turn)) => self.draw(Source::File(print), size, turn, (width, ROWS), look),
            Err(why) => Shown::Not(why),
        }
    }

    /// A picture that went with a message, from the Ledger at `ledger`.
    pub fn show_sent(&self, ledger: &Path, sent: &Attachment, width: u16, look: Look) -> Shown {
        let source = Source::Sent(ledger.to_owned(), sent.image.clone());
        let size = (sent.width.max(1), sent.height.max(1));
        let room = (width, SENT_ROWS);
        self.draw(source, size, Orientation::NoTransforms, room, look)
    }

    /// The picture at `source`, of `size` pixels, in `room` columns and rows at most.
    fn draw(
        &self,
        source: Source,
        size: (u32, u32),
        turn: Orientation,
        room: (u16, u16),
        look: Look,
    ) -> Shown {
        let font = self.picker.as_ref().map_or((10, 20), |p| {
            let f = p.font_size();
            (f.width.max(1), f.height.max(1))
        });
        let cells = cells(size, font, (room.0.max(1), room.1));
        let drawn = match &self.picker {
            Some(_) => look.palette.name.to_owned(),
            None => format!("{} {} {:?}", look.palette.name, look.renderer, look.mode),
        };
        let key = (source, cells, drawn);
        let mut made = self.made.borrow_mut();
        if let Some((state, used)) = made.get_mut(&key) {
            *used = self.frame.get();
            return match state {
                State::Waiting => Shown::Waiting(cells.1),
                State::Pixels(p) => Shown::Pixels(p.clone()),
                State::Ink(rows) => Shown::Ink(rows.clone()),
                State::Failed(why) => Shown::Not(why.clone()),
            };
        }
        made.insert(key.clone(), (State::Waiting, self.frame.get()));
        self.order(Order {
            key,
            turn,
            look,
            picker: self.picker.clone(),
        });
        Shown::Waiting(cells.1)
    }

    /// Where `path` really is, links followed, when that is in the project.
    fn inside(&self, path: &Path) -> Result<PathBuf, String> {
        let real = path.canonicalize().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "no such file".to_owned(),
            _ => e.to_string(),
        })?;
        match self.within.iter().any(|d| real.starts_with(d)) {
            true => Ok(real),
            false => Err("outside the project".into()),
        }
    }

    fn order(&self, order: Order) {
        let mut orders = self.orders.borrow_mut();
        let to = orders.get_or_insert_with(|| {
            let (tx, rx) = channel::<Order>();
            let done = self.done.0.clone();
            std::thread::spawn(move || {
                for order in rx {
                    // a decoder that panics loses its own picture only
                    let made = std::panic::catch_unwind(|| make(&order))
                        .unwrap_or_else(|_| Err("it cannot be read".into()));
                    if done.send((order.key, made)).is_err() {
                        return;
                    }
                }
            });
            tx
        });
        let _ = to.send(order);
    }
}

fn print(path: &Path) -> Result<Print, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a file".into());
    }
    if meta.len() > BYTES {
        return Err("too large to draw".into());
    }
    Ok(Print {
        path: path.to_owned(),
        len: meta.len(),
        changed: meta.modified().ok(),
    })
}

trait Bytes: BufRead + Seek {}
impl<T: BufRead + Seek> Bytes for T {}

fn open(source: &Source) -> Result<Box<dyn Bytes>, String> {
    Ok(match source {
        Source::File(print) => {
            let file = File::open(&print.path).map_err(|e| e.to_string())?;
            Box::new(BufReader::new(file))
        }
        Source::Sent(ledger, hash) => {
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
            let conn = Connection::open_with_flags(ledger, flags).map_err(|e| e.to_string())?;
            let patience = Duration::from_secs(5); // others write to it
            conn.busy_timeout(patience).map_err(|e| e.to_string())?;
            Box::new(Cursor::new(
                picture_bytes(&conn, hash).map_err(|e| e.to_string())?,
            ))
        }
    })
}

fn decoder(source: &Source) -> Result<impl ImageDecoder + use<>, String> {
    let reader = ImageReader::new(open(source)?)
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if reader.format().is_none() {
        return Err("not a picture that can be drawn here".into());
    }
    reader.into_decoder().map_err(|e| e.to_string())
}

/// How large a picture is, the way up it is meant to be seen.
fn head(source: &Source) -> Head {
    let mut decoder = decoder(source)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return Err("it is empty".into());
    }
    if u64::from(w) * u64::from(h) > PIXELS {
        return Err("too large to draw".into());
    }
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let across = matches!(
        turn,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    Ok((if across { (h, w) } else { (w, h) }, turn))
}

/// The cells a picture of `(w, h)` pixels takes: its own size, or as large as `max` lets it be.
fn cells((w, h): (u32, u32), font: (u16, u16), max: (u16, u16)) -> (u16, u16) {
    let (w, h) = (f64::from(w), f64::from(h));
    let (fw, fh) = (f64::from(font.0), f64::from(font.1));
    let k = (f64::from(max.0) * fw / w)
        .min(f64::from(max.1) * fh / h)
        .min(1.0);
    let fit = |px: f64, cell: f64, max: u16| ((px * k / cell).ceil() as u16).clamp(1, max);
    (fit(w, fw, max.0), fit(h, fh, max.1))
}

fn make(order: &Order) -> Result<Made, String> {
    let (source, (cols, rows), _) = &order.key;
    let mut img = DynamicImage::from_decoder(decoder(source)?).map_err(|e| e.to_string())?;
    img.apply_orientation(order.turn);
    let bg = order.look.palette.bg;
    let Some(picker) = &order.picker else {
        let ink = Ink::new(order.look.palette, order.look.mode);
        let style = Style::new().fg(ink.ink).bg(ink.bg);
        let rows = field(&img, (*cols, *rows), order.look);
        let line = |r| Line::from(Span::styled(r, style));
        return Ok(Made::Ink(rows.into_iter().map(line).collect()));
    };
    let font = picker.font_size();
    let (w, h) = (
        u32::from(*cols) * u32::from(font.width),
        u32::from(*rows) * u32::from(font.height),
    );
    // never larger than it is, on whole cells of the background
    let img = match img.width() > w || img.height() > h {
        true => img.resize(w, h, imageops::FilterType::Triangle),
        false => img,
    };
    let mut canvas = RgbaImage::from_pixel(w, h, Rgba([bg.0, bg.1, bg.2, 255]));
    imageops::overlay(&mut canvas, &img.to_rgba8(), 0, 0);
    SlicedProtocol::new(picker, canvas.into(), Some(Size::new(*cols, *rows)))
        .map(Made::Pixels)
        .map_err(|e| e.to_string())
}

/// `img` as a brightness field in `(cols, rows)` cells. Its own darkest and brightest tones are
/// taken as black and white, so that a pale screenshot still has a shape.
fn field(img: &DynamicImage, (cols, rows): (u16, u16), look: Look) -> Vec<String> {
    let (w, h) = (u32::from(cols) * 2, u32::from(rows) * 4);
    let bg = look.palette.bg;
    let light = |r: u8, g: u8, b: u8| {
        (0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)) / 255.0
    };
    let small = img
        .resize_exact(w, h, imageops::FilterType::Triangle)
        .to_rgba8();
    let field: Vec<f64> = small
        .pixels()
        .map(|Rgba([r, g, b, a])| {
            let a = f64::from(*a) / 255.0;
            light(*r, *g, *b) * a + light(bg.0, bg.1, bg.2) * (1.0 - a)
        })
        .collect();
    let mut sorted = field.clone();
    sorted.sort_by(f64::total_cmp);
    let (low, high) = (sorted[sorted.len() / 50], sorted[sorted.len() * 49 / 50]);
    // on a light palette the ink is what is dark
    let dark_ink =
        light(look.palette.ink.0, look.palette.ink.1, look.palette.ink.2) < light(bg.0, bg.1, bg.2);
    let tone = |v: f64| {
        let v = match high - low {
            gap if gap > 0.05 => ((v - low) / gap).clamp(0.0, 1.0),
            _ => v,
        };
        if dark_ink { 1.0 - v } else { v }
    };
    (0..rows)
        .map(|row| {
            (0..cols)
                .map(|col| {
                    art::shade(look.renderer, (col, row), |x, y| {
                        let (x, y) = (usize::from(col) * 2 + x, usize::from(row) * 4 + y);
                        tone(field[y * w as usize + x])
                    })
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_shape_and_never_grows() {
        assert_eq!(cells((100, 100), (10, 20), (80, 20)), (10, 5));
        assert_eq!(cells((1600, 400), (10, 20), (80, 20)), (80, 10));
        assert_eq!(cells((400, 1600), (10, 20), (80, 20)), (10, 20));
        assert_eq!(cells((1, 1), (10, 20), (80, 20)), (1, 1));
        assert_eq!(cells((9000, 1), (10, 20), (80, 20)), (80, 1));
    }

    #[test]
    fn ink_shows_light_on_dark_and_dark_on_light() {
        // white on the left, black on the right
        let half = RgbaImage::from_fn(40, 40, |x, _| {
            let v = if x < 20 { 255 } else { 0 };
            Rgba([v, v, v, 255])
        });
        let half = DynamicImage::from(half);
        let look = |palette| Look {
            renderer: Renderer::Silhouette,
            palette,
            mode: ColorMode::TrueColor,
        };
        assert_eq!(field(&half, (4, 2), look(art::AEGEAN)), ["██  ", "██  "]);
        assert_eq!(field(&half, (4, 2), look(art::ARIADNE)), ["  ██", "  ██"]);
    }

    #[test]
    fn what_is_no_picture_says_why() {
        let look = Look {
            renderer: Renderer::Braille,
            palette: art::AEGEAN,
            mode: ColorMode::TrueColor,
        };
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let pictures = Pictures::within(vec![here.canonicalize().unwrap()]);
        let why = |path: &str| match pictures.show(&here.join(path), 10, look) {
            Shown::Not(why) => why,
            _ => panic!("{path} is shown"),
        };
        assert_eq!(why("gone.png"), "no such file");
        assert_eq!(why("src"), "not a file");
        assert_eq!(why("../../README.md"), "outside the project");
        assert_eq!(why("/etc/hostname"), "outside the project");
        assert_eq!(why("Cargo.toml"), "not a picture that can be drawn here");
    }
}
