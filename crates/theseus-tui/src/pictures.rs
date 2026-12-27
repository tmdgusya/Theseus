//! Pictures an answer shows. A terminal that can draw them gets the picture itself; any other
//! gets it as the opening scene is drawn: a brightness field, in ink, through the same renderer.
//!
//! Of an answer, only files of the project are shown. The bridge only reads, and an address in an
//! answer is not a reason to call on a stranger, so a picture on the web is named and linked
//! instead.
//! What the user sent with a message is drawn from the Ledger: it is what left the machine, and
//! it is there when the file is not.
//!
//! Decoding is slow, so it is done on a thread of its own. How many cells a picture takes is
//! known at once from the file's header, and nothing moves when the picture arrives.
//!
//! A picture that moves plays while it is in sight ([`crate::film`]), a few times, and then rests
//! on its first frame. It does so where frames cost little: not over ssh or in tmux, nor in ink.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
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
use ratatui_image::protocol::kitty::Kitty;
use ratatui_image::sliced::SlicedProtocol;
use rusqlite::{Connection, OpenFlags};
use theseus_lang::Phrase;
use theseus_ledger::{Attachment, files, picture_bytes};

use crate::art::{self, ColorMode, Ink, Palette, Renderer, Rgb};
use crate::film::{self, Film};
use crate::svg;

/// Most rows a picture takes.
const ROWS: u16 = 20;
/// Most rows of one the user sent, who knows it.
const SENT_ROWS: u16 = 8;
/// Larger files and larger pictures are named, not drawn.
const BYTES: u64 = 64 << 20;
const PIXELS: u64 = 100_000_000;
/// Pictures kept ready, before the ones no longer on screen are let go.
const KEPT: usize = 32;
/// Pictures that play at the same time.
const PLAYING: usize = 2;
/// Pixels sent to kitty for one frame of them: about 1.3 MB, which no key has to wait for.
const FRAME: u32 = 250_000;
/// The name of the threads that read pictures.
pub(crate) const THREAD: &str = "pictures";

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
    kind: Kind,
    look: Look,
    /// `None`: in ink.
    picker: Option<Picker>,
}

enum Made {
    Pixels(SlicedProtocol),
    Ink(Vec<Line<'static>>),
}

type Done = (Key, Result<Made, Phrase>);

enum State {
    Waiting,
    Pixels(Rc<SlicedProtocol>),
    Ink(Rc<Vec<Line<'static>>>),
    Failed(Phrase),
}

/// What stands where a picture was asked for.
pub(crate) enum Shown {
    /// It is being read, and will take these columns and rows.
    Waiting((u16, u16)),
    Pixels(Rc<SlicedProtocol>),
    Ink(Rc<Vec<Line<'static>>>),
    /// Why it cannot be shown.
    Not(Phrase),
}

impl Shown {
    /// The columns and rows it takes.
    pub fn cells(&self) -> (u16, u16) {
        match self {
            Shown::Waiting(cells) => *cells,
            Shown::Pixels(p) => (p.size().width, p.size().height),
            Shown::Ink(rows) => (
                rows.first().map_or(0, Line::width) as u16,
                rows.len() as u16,
            ),
            Shown::Not(_) => (0, 0),
        }
    }
}

/// What a file's beginning tells of it.
#[derive(Debug, Clone, Copy)]
struct Head {
    /// Its size in pixels, the way up it is meant to be seen.
    size: (u32, u32),
    /// It has no size of its own, only a shape, and takes the room there is.
    grows: bool,
    moves: bool,
    kind: Kind,
}

/// One that is in sight and moves.
struct Playing {
    film: Film,
    /// Which of the terminal's names it uses (`Pictures::names`).
    names: usize,
    /// The frame of the bridge it was last in sight in, in how many places then, and before.
    seen: u64,
    places: usize,
    before: usize,
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Pixels(Orientation),
    Svg,
}

pub(crate) struct Pictures {
    /// The folders a picture may be in: the project's, and that of its World.
    within: Vec<PathBuf>,
    /// What the terminal can draw. `None`: nothing, so pictures are drawn in ink.
    picker: Option<Picker>,
    heads: RefCell<HashMap<Print, Result<Head, Phrase>>>,
    /// Each with the frame it was last asked for in.
    made: RefCell<HashMap<Key, (State, u64)>>,
    frame: Cell<u64>,
    /// Pictures that move are let move.
    moving: bool,
    films: RefCell<HashMap<Key, Playing>>,
    /// What kitty is told to call the frames of each that plays, by turns: the frame in sight
    /// stays whole until the next one is, and the terminal keeps no more than these.
    names: [[u32; 2]; PLAYING],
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
            moving: false,
            films: RefCell::default(),
            names: std::array::from_fn(|i| {
                let name = std::process::id().wrapping_mul(0x9e37_79b1) & 0xffff_fff0;
                [name + 2 * i as u32 + 1, name + 2 * i as u32 + 2]
            }),
            orders: RefCell::default(),
            done: channel(),
        }
    }

    /// Draws with what the terminal answered it can do. `motion`: pictures may move.
    pub fn draw_with(&mut self, picker: Picker, motion: bool) {
        let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        let far =
            picker.tmux_detected() || ["TMUX", "SSH_CONNECTION", "SSH_TTY"].into_iter().any(set);
        let able = matches!(
            picker.protocol_type(),
            ProtocolType::Kitty | ProtocolType::Sixel
        );
        self.moving = motion && able && !far;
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
        for playing in self.films.borrow_mut().values_mut() {
            any |= playing.film.step();
        }
        any
    }

    /// How long until a picture that moves may have another frame. `None`: none moves.
    pub fn due(&self) -> Option<Duration> {
        let films = self.films.borrow();
        films.values().filter_map(|p| p.film.due()).min()
    }

    /// `shown`, which [`Pictures::show`] gave, is in sight in this frame: if it can move, it does.
    pub fn in_sight(&self, shown: &Rc<SlicedProtocol>) {
        if !self.moving {
            return;
        }
        let now = self.frame.get();
        let mut films = self.films.borrow_mut();
        let of = |p: &Playing| p.film.frame().is_some_and(|f| Rc::ptr_eq(f, shown));
        let made = self.made.borrow();
        let still = |(s, _): &(State, u64)| matches!(s, State::Pixels(p) if Rc::ptr_eq(p, shown));
        let key = films.iter().find(|(_, p)| of(p)).map(|(k, _)| k);
        let Some(key) = key.or_else(|| made.iter().find(|(_, m)| still(m)).map(|(k, _)| k)) else {
            return;
        };
        let key = key.clone();
        if let Some(playing) = films.get_mut(&key) {
            playing.places = match playing.seen == now {
                true => playing.places + 1,
                false => 1,
            };
            playing.seen = now;
            return;
        }
        let heads = self.heads.borrow();
        let Source::File(print) = &key.0 else {
            return; // the Ledger keeps no more than was sent
        };
        let moves = heads
            .get(print)
            .is_some_and(|h| h.as_ref().is_ok_and(|h| h.moves));
        let taken = |n: &usize| films.values().any(|p| p.names == *n && !p.film.over());
        let free = (0..PLAYING).find(|n| !taken(n));
        if let (true, Some(names)) = (moves, free) {
            let film = self.film(print, &key, names);
            let playing = Playing {
                film,
                names,
                seen: now,
                places: 1,
                before: 1,
            };
            films.insert(key, playing);
        }
    }

    fn film(&self, print: &Print, key: &Key, names: usize) -> Film {
        let (_, cells, drawn) = key;
        let palette = drawn.parse().unwrap_or_default();
        let picker = self.picker.clone();
        let (cells, mut names) = (*cells, self.names[names]);
        let mut bg = None;
        Film::play(&print.path, move |frame| {
            let img = DynamicImage::from(frame);
            let bg = *bg.get_or_insert_with(|| ground(&img, palette));
            names.swap(0, 1);
            pixels(img, cells, bg, picker.as_ref()?, Some(names[0])).ok()
        })
    }

    /// A frame begins: what the last ones did not show may be let go. `true`: a picture begins to
    /// move again, for which another frame is needed.
    pub fn next_frame(&self) -> bool {
        let now = self.frame.get() + 1;
        self.frame.set(now);
        let mut films = self.films.borrow_mut();
        // out of sight it stops, and begins anew when it is back or is shown once more
        let mut again = false;
        films.retain(|_, p| {
            let more = p.places > std::mem::replace(&mut p.before, p.places);
            let anew = p.film.over() && more;
            again |= anew;
            p.seen + 1 == now && !anew
        });
        let mut made = self.made.borrow_mut();
        if made.len() > KEPT {
            made.retain(|_, (s, used)| *used + 2 > now || matches!(s, State::Waiting));
        }
        again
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
            .or_insert_with(|| head(&print))
            .clone();
        match head {
            Ok(head) => self.draw(Source::File(print), head, (width, ROWS), look),
            Err(why) => Shown::Not(why),
        }
    }

    /// A picture that went with a message, from the Ledger at `ledger`. It is what the model got,
    /// so of one that moved it is the first frame.
    pub fn show_sent(&self, ledger: &Path, sent: &Attachment, width: u16, look: Look) -> Shown {
        let source = Source::Sent(ledger.to_owned(), sent.image.clone());
        let head = Head {
            size: (sent.width.max(1), sent.height.max(1)),
            grows: false,
            moves: false,
            kind: Kind::Pixels(Orientation::NoTransforms),
        };
        self.draw(source, head, (width, SENT_ROWS), look)
    }

    /// The picture at `source` in `room` columns and rows at most.
    fn draw(&self, source: Source, head: Head, room: (u16, u16), look: Look) -> Shown {
        let font = self.picker.as_ref().map_or((10, 20), |p| {
            let f = p.font_size();
            (f.width.max(1), f.height.max(1))
        });
        let cells = cells(head.size, head.grows, font, (room.0.max(1), room.1));
        let drawn = match &self.picker {
            Some(_) => look.palette.name.to_owned(),
            None => format!("{} {} {:?}", look.palette.name, look.renderer, look.mode),
        };
        let key = (source, cells, drawn);
        let mut made = self.made.borrow_mut();
        if let Some((state, used)) = made.get_mut(&key) {
            *used = self.frame.get();
            let films = self.films.borrow();
            if let Some(frame) = films.get(&key).and_then(|p| p.film.frame()) {
                return Shown::Pixels(frame.clone());
            }
            return match state {
                State::Waiting => Shown::Waiting(cells),
                State::Pixels(p) => Shown::Pixels(p.clone()),
                State::Ink(rows) => Shown::Ink(rows.clone()),
                State::Failed(why) => Shown::Not(why.clone()),
            };
        }
        made.insert(key.clone(), (State::Waiting, self.frame.get()));
        self.order(Order {
            key,
            kind: head.kind,
            look,
            picker: self.picker.clone(),
        });
        Shown::Waiting(cells)
    }

    /// Where `path` really is, links followed, when that is in the project.
    fn inside(&self, path: &Path) -> Result<PathBuf, Phrase> {
        let real = path.canonicalize().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Phrase::of(|l| l.pic.no_file),
            _ => e.to_string().into(),
        })?;
        match self.within.iter().any(|d| real.starts_with(d)) {
            true => Ok(real),
            false => Err(Phrase::of(|l| l.pic.outside)),
        }
    }

    fn order(&self, order: Order) {
        let mut orders = self.orders.borrow_mut();
        let to = orders.get_or_insert_with(|| {
            let (tx, rx) = channel::<Order>();
            let done = self.done.0.clone();
            let thread = std::thread::Builder::new().name(THREAD.into());
            let _ = thread.spawn(move || {
                for order in rx {
                    // a decoder that panics loses its own picture only
                    let made = std::panic::catch_unwind(|| make(&order))
                        .unwrap_or_else(|_| Err(Phrase::of(|l| l.pic.cannot_read)));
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

fn print(path: &Path) -> Result<Print, Phrase> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(Phrase::of(|l| l.pic.not_a_file));
    }
    if meta.len() > BYTES {
        return Err(Phrase::of(|l| l.pic.too_large_to_draw));
    }
    Ok(Print {
        path: path.to_owned(),
        len: meta.len(),
        changed: meta.modified().ok(),
    })
}

trait Bytes: BufRead + Seek {}
impl<T: BufRead + Seek> Bytes for T {}

fn open(source: &Source) -> Result<Box<dyn Bytes>, Phrase> {
    Ok(match source {
        Source::File(print) => {
            let file = files::open(&print.path)?;
            Box::new(BufReader::new(file))
        }
        Source::Sent(ledger, hash) => {
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
            let conn = Connection::open_with_flags(ledger, flags).map_err(|e| e.to_string())?;
            files::opened(ledger);
            let patience = Duration::from_secs(5); // others write to it
            conn.busy_timeout(patience).map_err(|e| e.to_string())?;
            Box::new(Cursor::new(
                picture_bytes(&conn, hash).map_err(|e| e.to_string())?,
            ))
        }
    })
}

fn decoder(source: &Source) -> Result<impl ImageDecoder + use<>, Phrase> {
    let reader = ImageReader::new(open(source)?)
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if reader.format().is_none() {
        return Err(Phrase::of(|l| l.pic.no_picture));
    }
    reader.into_decoder().map_err(|e| e.to_string().into())
}

/// What the beginning of a file tells.
fn head(print: &Print) -> Result<Head, Phrase> {
    let path = &print.path;
    let mut decoder = match decoder(&Source::File(print.clone())) {
        Ok(decoder) => decoder,
        Err(why) => {
            return match svg::size(path) {
                Some((size, own)) => Ok(Head {
                    size,
                    grows: !own,
                    moves: false,
                    kind: Kind::Svg,
                }),
                None => Err(why),
            };
        }
    };
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return Err(Phrase::of(|l| l.pic.empty));
    }
    if u64::from(w) * u64::from(h) > PIXELS {
        return Err(Phrase::of(|l| l.pic.too_large_to_draw));
    }
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let across = matches!(
        turn,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    Ok(Head {
        size: if across { (h, w) } else { (w, h) },
        grows: false,
        moves: film::moves(path, u64::from(w) * u64::from(h)),
        kind: Kind::Pixels(turn),
    })
}

/// The cells a picture of `(w, h)` pixels takes: its own size, or as large as `max` lets it be.
/// That is two columns at least where there is room: sixel and iTerm2 leave the terminal's cursor
/// somewhere else, and the cell right after the one they are sent in would be written there.
fn cells((w, h): (u32, u32), grows: bool, font: (u16, u16), max: (u16, u16)) -> (u16, u16) {
    let (w, h) = (f64::from(w), f64::from(h));
    let (fw, fh) = (f64::from(font.0), f64::from(font.1));
    let k = (f64::from(max.0) * fw / w)
        .min(f64::from(max.1) * fh / h)
        .min(if grows { f64::MAX } else { 1.0 });
    let fit = |px: f64, cell: f64, max: u16| ((px * k / cell).ceil() as u16).clamp(1, max);
    (fit(w, fw, max.0).max(max.0.min(2)), fit(h, fh, max.1))
}

/// The SVG at `path`, drawn as `img`, without what is left of its last cells: that is no part of
/// the drawing, nor to be seen through.
fn drawing(img: DynamicImage, path: &Path) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    let (dw, dh) = svg::size(path).map_or((w, h), |(size, _)| size);
    let (dw, dh) = (f64::from(dw.max(1)), f64::from(dh.max(1)));
    let k = (f64::from(w) / dw).min(f64::from(h) / dh);
    let side = |n: f64, all: u32| ((n * k) as u32).clamp(1, all);
    img.crop_imm(0, 0, side(dw, w), side(dh, h))
}

fn make(order: &Order) -> Result<Made, Phrase> {
    let (source, (cols, rows), _) = &order.key;
    let font = order.picker.as_ref().map(Picker::font_size);
    let font = font.map_or((10, 20), |f| (f.width.max(1), f.height.max(1)));
    let (w, h) = (
        u32::from(*cols) * u32::from(font.0),
        u32::from(*rows) * u32::from(font.1),
    );
    let img: DynamicImage = match (order.kind, source) {
        (Kind::Svg, Source::File(print)) => {
            drawing(svg::draw(&print.path, (w, h))?.into(), &print.path)
        }
        (Kind::Svg, Source::Sent(..)) => return Err(Phrase::of(|l| l.pic.cannot_draw)),
        (Kind::Pixels(turn), source) => {
            let img = DynamicImage::from_decoder(decoder(source)?);
            let mut img = img.map_err(|e| e.to_string())?;
            img.apply_orientation(turn);
            img
        }
    };
    let bg = ground(&img, order.look.palette);
    let Some(picker) = &order.picker else {
        let ink = Ink::new(order.look.palette, order.look.mode);
        let style = Style::new().fg(ink.ink).bg(ink.bg);
        let rows = field(&img, (*cols, *rows), order.look, bg);
        let line = |r| Line::from(Span::styled(r, style));
        return Ok(Made::Ink(rows.into_iter().map(line).collect()));
    };
    pixels(img, (*cols, *rows), bg, picker, None).map(Made::Pixels)
}

/// `img` on `bg` for the terminal, never larger than it is, on whole cells. `name`: what kitty
/// calls it, instead of a name of its own.
fn pixels(
    img: DynamicImage,
    (cols, rows): (u16, u16),
    bg: Rgb,
    picker: &Picker,
    name: Option<u32>,
) -> Result<SlicedProtocol, Phrase> {
    let (font, size) = (picker.font_size(), Size::new(cols, rows));
    let (w, h) = (
        u32::from(cols) * u32::from(font.width.max(1)),
        u32::from(rows) * u32::from(font.height.max(1)),
    );
    let img = match img.width() > w || img.height() > h {
        true => img.resize(w, h, imageops::FilterType::Triangle),
        false => img,
    };
    let mut canvas = RgbaImage::from_pixel(w, h, Rgba([bg.0, bg.1, bg.2, 255]));
    imageops::overlay(&mut canvas, &img.to_rgba8(), 0, 0);
    let canvas = DynamicImage::from(canvas);
    match (name, picker.protocol_type()) {
        (Some(name), ProtocolType::Kitty) => {
            let tmux = picker.tmux_detected();
            // it is sent whole, and the terminal stretches it to its cells
            let much = (f64::from(FRAME) / (f64::from(w) * f64::from(h))).sqrt();
            let canvas = match much < 1.0 {
                true => {
                    let side = |n: u32| (f64::from(n) * much).round().max(1.0) as u32;
                    canvas.resize_exact(side(w), side(h), imageops::FilterType::Triangle)
                }
                false => canvas,
            };
            Kitty::new(canvas, size, name, tmux, false, false).map(SlicedProtocol::Kitty)
        }
        _ => SlicedProtocol::new(picker, canvas, Some(size)),
    }
    .map_err(|e| e.to_string().into())
}

fn light(r: u8, g: u8, b: u8) -> f64 {
    (0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)) / 255.0
}

/// What `img` is laid on where it can be seen through: the background, or the ink if too much
/// would be lost on that. Most such pictures were drawn with a white page in mind, so on a dark
/// background a few dark lines or words are too much; on a light one, only most of the picture.
fn ground(img: &DynamicImage, palette: Palette) -> Rgb {
    if !img.color().has_alpha() {
        return palette.bg;
    }
    let Rgb(r, g, b) = palette.bg;
    let bg = light(r, g, b);
    let img = img.to_rgba8();
    let some = (img.pixels().len() / 40_000) | 1;
    let (mut all, mut seen, mut lost) = (0.0, 0.0, 0.0);
    for Rgba([r, g, b, a]) in img.pixels().step_by(some) {
        let a = f64::from(*a) / 255.0;
        all += 1.0;
        seen += a;
        if (light(*r, *g, *b) - bg).abs() < 0.2 {
            lost += a;
        }
    }
    let much = if bg < 0.5 { 0.01 } else { 0.5 };
    match seen < all * 0.99 && lost > seen * much {
        true => palette.ink,
        false => palette.bg,
    }
}

/// `img`, laid on `bg`, as a brightness field in `(cols, rows)` cells. Its own darkest and brightest tones are
/// taken as black and white, so that a pale screenshot still has a shape.
fn field(img: &DynamicImage, (cols, rows): (u16, u16), look: Look, bg: Rgb) -> Vec<String> {
    let (w, h) = (u32::from(cols) * 2, u32::from(rows) * 4);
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
    let Palette { ink, bg: paper, .. } = look.palette;
    let dark_ink = light(ink.0, ink.1, ink.2) < light(paper.0, paper.1, paper.2);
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
        assert_eq!(cells((100, 100), false, (10, 20), (80, 20)), (10, 5));
        assert_eq!(cells((1600, 400), false, (10, 20), (80, 20)), (80, 10));
        assert_eq!(cells((400, 1600), false, (10, 20), (80, 20)), (10, 20));
        assert_eq!(cells((1, 1), false, (10, 20), (80, 20)), (2, 1));
        assert_eq!(cells((1, 1), false, (10, 20), (1, 20)), (1, 1));
        assert_eq!(cells((9000, 1), false, (10, 20), (80, 20)), (80, 1));
        // a drawing that has only a shape takes the room
        assert_eq!(cells((1000, 500), true, (10, 20), (30, 20)), (30, 8));
        assert_eq!(cells((1000, 1000), true, (10, 20), (99, 20)), (40, 20));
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
        assert_eq!(
            field(&half, (4, 2), look(art::AEGEAN), art::AEGEAN.bg),
            ["██  ", "██  "]
        );
        assert_eq!(
            field(&half, (4, 2), look(art::ARIADNE), art::ARIADNE.bg),
            ["  ██", "  ██"]
        );
    }

    #[test]
    fn lines_drawn_for_a_white_page_are_not_lost_on_a_dark_one() {
        let lines = |v: u8, a: u8| {
            let img = RgbaImage::from_fn(40, 40, |x, _| match x % 4 {
                0 => Rgba([v, v, v, 255]),
                _ => Rgba([0, 0, 0, a]),
            });
            DynamicImage::from(img)
        };
        let on = |img, palette: Palette| ground(&img, palette) == palette.bg;
        assert!(!on(lines(0, 0), art::AEGEAN));
        assert!(on(lines(0, 0), art::ARIADNE));
        assert!(on(lines(255, 0), art::AEGEAN));
        assert!(!on(lines(255, 0), art::ARIADNE));
        // white boxes joined by a few black lines
        let boxes = |palette| {
            let img = RgbaImage::from_fn(40, 40, |x, y| match (x, y) {
                (0..15, _) => Rgba([255; 4]),
                (_, 0..1) => Rgba([0, 0, 0, 255]),
                _ => Rgba([0; 4]),
            });
            on(img.into(), palette)
        };
        assert!(!boxes(art::AEGEAN));
        // nothing to see through: a dark picture stays as it is
        assert!(on(lines(0, 255), art::AEGEAN));
    }

    #[test]
    fn a_drawing_with_no_hole_in_it_gets_no_dark_edge() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.svg");
        // four rows of cells and a bit
        let text = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 84"><rect width="100" height="84" fill="#fff"/></svg>"##;
        std::fs::write(&path, text).unwrap();
        let img = RgbaImage::from_fn(100, 100, |_, y| {
            Rgba([255, 255, 255, 255 * u8::from(y < 84)])
        });
        let img = DynamicImage::from(img);
        assert_eq!(ground(&img, art::ARIADNE), art::ARIADNE.ink);
        assert_eq!(ground(&drawing(img, &path), art::ARIADNE), art::ARIADNE.bg);
    }

    #[test]
    fn one_that_moves_plays_while_it_is_in_sight() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().canonicalize().unwrap();
        let file = here.join("a.gif");
        let forever = image::codecs::gif::Repeat::Infinite;
        film::tests::gif(&file, &[(0, 100), (255, 100)], forever);
        let mut pictures = Pictures::within(vec![here]);
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Kitty);
        pictures.picker = Some(picker);
        pictures.moving = true;
        let look = Look {
            renderer: Renderer::Braille,
            palette: art::AEGEAN,
            mode: ColorMode::TrueColor,
        };
        // draws frames with the picture in so many places until `done`
        let draw = |places: usize, done: &dyn Fn() -> bool| {
            for _ in 0..1000 {
                pictures.arrived();
                if let Shown::Pixels(p) = pictures.show(&file, 10, look) {
                    (0..places).for_each(|_| pictures.in_sight(&p));
                }
                let again = pictures.next_frame();
                if done() {
                    return again;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("it takes too long");
        };
        let plays = || pictures.due().is_some();
        let over = || !pictures.films.borrow().is_empty() && !plays();
        draw(1, &plays);
        draw(1, &over);
        // it rests as long as it stays there
        assert!(!draw(1, &|| true));
        assert!(over());
        // shown in one more place, it plays again
        assert!(draw(2, &|| true));
        draw(2, &plays);
        // out of sight nothing plays
        draw(0, &|| true);
        assert!(!plays());
        pictures.moving = false;
        for _ in 0..3 {
            if let Shown::Pixels(p) = pictures.show(&file, 10, look) {
                pictures.in_sight(&p);
            }
        }
        assert!(pictures.films.borrow().is_empty());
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
            Shown::Not(why) => why.en().to_owned(),
            _ => panic!("{path} is shown"),
        };
        assert_eq!(why("gone.png"), "no such file");
        assert_eq!(why("src"), "not a file");
        assert_eq!(why("../../README.md"), "outside the project");
        assert_eq!(why("/etc/hostname"), "outside the project");
        assert_eq!(why("Cargo.toml"), "not a picture that can be drawn here");
    }
}
