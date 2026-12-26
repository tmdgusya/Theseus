//! Drawings (SVG). One can be written to take for ever, or all the memory there is, and what
//! overflows a stack cannot be caught. So a drawing is drawn by another process of this same
//! program, which can be stopped ([`draw`] starts it, [`child`] is it). It gets the drawing's
//! text and nothing else, runs no scripts, and follows no address: what the drawing refers to
//! beside itself is left out, as in any browser that shows it as a picture. It reads only fonts.

use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use image::RgbaImage;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::fontdb::{Database, Family, Query};
use resvg::usvg::{FontdbResolver, ImageHrefResolver, Options, Resolvers, Tree};
use theseus_lang::Phrase;

/// The argument that makes this program draw, followed by the width and height in pixels.
pub(crate) const WORD: &str = "draw-svg";
/// Larger ones are named, not drawn.
const BYTES: u64 = 8 << 20;
/// As far into the file as its first element is looked for.
const HEAD: u64 = 64 << 10;
/// Elements inside elements.
const DEPTH: u32 = 256;
/// The most pixels asked for: more than the part of a screen a picture takes.
const PIXELS: u64 = 1 << 24;
const TIME: Duration = Duration::from_secs(5);
#[cfg(unix)]
const MEMORY: u64 = 2 << 30;

/// How large the drawing at `path` says it is, and whether it has that size: one that only says
/// what shape it has takes the room there is. `None`: it is no drawing.
pub(crate) fn size(path: &Path) -> Option<((u32, u32), bool)> {
    let mut head = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(HEAD).read_to_end(&mut head).ok()?;
    size_in(&head)
}

/// The same of a drawing's text, or of its beginning.
pub(crate) fn size_in(text: &[u8]) -> Option<((u32, u32), bool)> {
    let head = &text[..text.len().min(HEAD as usize)];
    said(&String::from_utf8_lossy(head))
}

fn said(text: &str) -> Option<((u32, u32), bool)> {
    let tag = root(text)?;
    let side = |name| attribute(tag, name).and_then(length);
    let shape = attribute(tag, "viewBox").and_then(|v| {
        let mut n = v
            .split([' ', ',', '\t', '\n', '\r'])
            .filter(|n| !n.is_empty())
            .map(|n| n.parse::<f64>().ok().filter(|n| n.is_finite()));
        let (w, h) = (n.nth(2)??, n.next()??);
        (w > 0.0 && h > 0.0).then_some((w, h))
    });
    let (w, h, own) = match (side("width"), side("height"), shape) {
        (Some(w), Some(h), _) => (w, h, true),
        (Some(w), None, Some((sw, sh))) => (w, w * sh / sw, true),
        (None, Some(h), Some((sw, sh))) => (h * sw / sh, h, true),
        (None, None, Some((w, h))) => (w, h, false),
        // what it says is all there is to go by; a browser takes the same
        (w, h, None) => (w.unwrap_or(300.0), h.unwrap_or(150.0), true),
    };
    // small shapes keep their proportions
    let k = if own { 1.0 } else { 1000.0 / w.max(h) };
    let whole = |n: f64| (n * k).ceil().clamp(1.0, 1e6) as u32;
    Some(((whole(w), whole(h)), own))
}

/// The attributes of the first element, if that is `svg`.
fn root(text: &str) -> Option<&str> {
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    loop {
        let after = if let Some(note) = rest.strip_prefix("<!--") {
            note.split_once("-->")?.1
        } else if let Some(told) = rest.strip_prefix("<?") {
            told.split_once("?>")?.1
        } else if rest.starts_with("<!") {
            let end = rest.find('>')?;
            match rest.find('[').filter(|open| *open < end) {
                Some(open) => rest[open..].split_once(']')?.1.split_once('>')?.1,
                None => &rest[end + 1..],
            }
        } else {
            break;
        };
        rest = after.trim_start();
    }
    let name = rest.strip_prefix('<')?;
    let end = name.find(|c: char| c.is_whitespace() || c == '>' || c == '/')?;
    let (name, tag) = name.split_at(end);
    let name = name.split_once(':').map_or(name, |(_, name)| name);
    let mut quote = None;
    let end = tag.find(|c| match (quote, c) {
        (None, '"' | '\'') => {
            quote = Some(c);
            false
        }
        (Some(q), c) if q == c => {
            quote = None;
            false
        }
        (None, '>') => true,
        _ => false,
    })?;
    (name == "svg").then_some(&tag[..end])
}

fn attribute<'a>(mut tag: &'a str, name: &str) -> Option<&'a str> {
    loop {
        let (key, rest) = tag.split_once('=')?;
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, rest) = rest[1..].split_once(quote)?;
        if key.trim() == name {
            return Some(value.trim());
        }
        tag = rest;
    }
}

/// A length in pixels. `None`: it depends on what is around the drawing.
fn length(text: &str) -> Option<f64> {
    let unit = text.trim_start_matches(|c: char| c.is_ascii_digit() || "+-.".contains(c));
    let n: f64 = text[..text.len() - unit.len()].parse().ok()?;
    let k = match unit.trim() {
        "" | "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "em" | "rem" => 16.0,
        "ex" => 8.0,
        _ => return None,
    };
    Some(n * k).filter(|n| *n > 0.0)
}

/// The drawing at `path` as large as it fits into `(w, h)` pixels, from the left and the top.
pub(crate) fn draw(path: &Path, size: (u32, u32)) -> Result<RgbaImage, Phrase> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > BYTES {
        return Err(Phrase::of(|l| l.pic.too_large_to_draw));
    }
    draw_text(std::fs::read(path).map_err(|e| e.to_string())?, size)
}

/// The same of a drawing's text.
pub(crate) fn draw_text(text: Vec<u8>, size: (u32, u32)) -> Result<RgbaImage, Phrase> {
    // the very program that runs, also when a newer one has taken its place on disk
    let myself = Path::new("/proc/self/exe");
    let program = match myself.exists() {
        true => myself.to_owned(),
        false => std::env::current_exe().map_err(|e| e.to_string())?,
    };
    draw_with(Command::new(program), text, size, TIME)
}

fn draw_with(
    mut program: Command,
    text: Vec<u8>,
    (w, h): (u32, u32),
    time: Duration,
) -> Result<RgbaImage, Phrase> {
    if text.len() as u64 > BYTES {
        return Err(Phrase::of(|l| l.pic.too_large_to_draw));
    }
    let mut child = program
        .args([WORD, &w.to_string(), &h.to_string()])
        .env_clear()
        // where fonts are
        .envs(std::env::vars_os().filter(|(name, _)| {
            name == "HOME" || name.to_str().is_some_and(|n| n.starts_with("XDG_"))
        }))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let (done, drawn) = channel();
    if let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) {
        let len = u64::from(w) * u64::from(h) * 4;
        std::thread::spawn(move || {
            let mut pixels = Vec::new();
            let _ = to.write_all(&text);
            drop(to);
            let _ = from.take(len).read_to_end(&mut pixels);
            let _ = done.send(pixels);
        });
    }
    let drawn = drawn.recv_timeout(time);
    // it is done, or will never be
    let _ = child.kill();
    let _ = child.wait();
    let pixels = drawn.map_err(|_| Phrase::of(|l| l.pic.too_slow))?;
    // it fell short: the drawing is broken, or asks for too much
    RgbaImage::from_raw(w, h, pixels).ok_or_else(|| Phrase::of(|l| l.pic.cannot_draw))
}

/// Draws the text on stdin and writes the pixels to stdout, if that is what `args` ask for.
/// `Some(true)`: it did. Everything else this program does begins after this.
pub fn child(mut args: impl Iterator<Item = String>) -> Option<bool> {
    if args.next()? != WORD {
        return None;
    }
    let mut side = || args.next()?.parse::<u32>().ok();
    let (Some(w), Some(h)) = (side(), side()) else {
        return Some(false);
    };
    confine();
    let mut text = Vec::new();
    let read = io::stdin().take(BYTES).read_to_end(&mut text);
    let drawn = read.ok().and_then(|_| render(&text, (w, h)));
    Some(drawn.is_some_and(|pixels| {
        let mut out = io::stdout();
        out.write_all(&pixels).and_then(|()| out.flush()).is_ok()
    }))
}

/// Gives up more memory and time than a drawing needs, and leaves no trace of a crash.
fn confine() {
    #[cfg(unix)]
    {
        use rustix::process::{Resource, Rlimit, setrlimit};
        let most = |n| Rlimit {
            current: Some(n),
            maximum: Some(n),
        };
        let _ = setrlimit(Resource::As, most(MEMORY));
        let _ = setrlimit(Resource::Cpu, most(TIME.as_secs() + 1));
        let _ = setrlimit(Resource::Core, most(0));
    }
    #[cfg(target_os = "linux")]
    let _ = rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable);
}

fn render(text: &[u8], (w, h): (u32, u32)) -> Option<Vec<u8>> {
    if u64::from(w) * u64::from(h) > PIXELS {
        return None;
    }
    let fonts = FontdbResolver::new(fonts);
    let resolvers = Resolvers {
        // pictures within the drawing's own text only
        image_href: ImageHrefResolver {
            resolve_data: ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _, _| None),
        },
        font: &fonts,
    };
    let options = Options {
        max_depth: DEPTH,
        ..Options::default()
    };
    let tree = Tree::from_data(text, &options, &resolvers).ok()?;
    let k = (w as f32 / tree.size().width()).min(h as f32 / tree.size().height());
    let mut pixels = Pixmap::new(w, h)?;
    resvg::render(&tree, Transform::from_scale(k, k), &mut pixels.as_mut());
    Some(pixels.take_demultiplied())
}

/// The fonts of this computer. Where a kind of font is not among them, another stands for it:
/// words in the wrong font are better than none.
fn fonts() -> Arc<Database> {
    let mut db = Database::new();
    db.load_system_fonts();
    let has = |db: &Database, family| {
        let query = Query {
            families: &[family],
            ..Query::default()
        };
        db.query(&query).is_some()
    };
    let name = |mono| {
        let mut faces = db.faces().filter(|f| f.monospaced == mono);
        let first = faces.next().and_then(|f| f.families.first());
        first.map(|(name, _)| name.clone())
    };
    let known = [
        "Noto Sans",
        "DejaVu Sans",
        "Liberation Sans",
        "Arial",
        "Helvetica",
    ];
    let known = known.into_iter().find(|n| has(&db, Family::Name(n)));
    let any = known
        .map(str::to_owned)
        .or_else(|| name(false).or(name(true)));
    let mono = name(true).or_else(|| any.clone());
    let (Some(any), Some(mono)) = (any, mono) else {
        return Arc::new(db);
    };
    if !has(&db, Family::SansSerif) {
        db.set_sans_serif_family(&any);
    }
    if !has(&db, Family::Serif) {
        db.set_serif_family(&any);
    }
    if !has(&db, Family::Cursive) {
        db.set_cursive_family(&any);
    }
    if !has(&db, Family::Fantasy) {
        db.set_fantasy_family(&any);
    }
    if !has(&db, Family::Monospace) {
        db.set_monospace_family(&mono);
    }
    Arc::new(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_says_how_large_it_is() {
        let plain = r#"<svg xmlns="x" width="40" height='30px'>"#;
        assert_eq!(said(plain), Some(((40, 30), true)));
        let told = "\u{feff}<?xml version=\"1.0\"?>\n<!-- a > b -->\n\
            <!DOCTYPE svg [ <!ENTITY a \">\"> ]>\n\
            <s:svg data-width=\"9\" viewBox=\"0 0 20 10\" a=\">\" width=\"1in\">";
        assert_eq!(said(told), Some(((96, 48), true)));
        // only a shape: it takes the room there is
        assert_eq!(
            said("<svg viewBox='0,0 24 12'/>"),
            Some(((1000, 500), false))
        );
        assert_eq!(
            said("<svg width='100%' viewBox='0 0 2 4'>").unwrap().0,
            (500, 1000)
        );
        assert_eq!(said("<svg>"), Some(((300, 150), true)));
        assert_eq!(said("<svg width='-4' height='1e'>").unwrap().0, (300, 150));
        for no in [
            "",
            "<html><svg width='1' height='1'>",
            "svg",
            "<svg width='1",
            "<!--",
        ] {
            assert_eq!(said(no), None, "{no:?}");
        }
    }

    #[test]
    fn it_is_drawn_to_fit_and_reads_nothing_beside_itself() {
        let dir = tempfile::tempdir().unwrap();
        let beside = dir.path().join("red.svg");
        std::fs::write(
            &beside,
            "<svg width='9' height='9'><rect fill='red'/></svg>",
        )
        .unwrap();
        let text = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' \
             viewBox='0 0 2 1'><script>while(1);</script>\
             <rect width='1' height='1' fill='#0000ff'/>\
             <image xlink:href='{}' x='1' width='1' height='1'/></svg>",
            beside.display()
        );
        let pixels = render(text.as_bytes(), (40, 40)).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 40 + x) * 4..][..4];
        assert_eq!(at(5, 5), [0, 0, 255, 255]);
        assert_eq!(at(30, 5), [0, 0, 0, 0], "another file");
        assert_eq!(at(5, 30), [0, 0, 0, 0], "below it");
        assert_eq!(render(b"<svg", (40, 40)), None);
        assert_eq!(render(text.as_bytes(), (99999, 99999)), None);
    }

    #[test]
    fn what_takes_too_long_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.svg");
        std::fs::write(&file, "<svg/>").unwrap();
        let by = |script: &str, time| {
            let mut sh = Command::new("/bin/sh");
            sh.args(["-c", script]);
            draw_with(sh, std::fs::read(&file).unwrap(), (1, 1), time).map(|img| img.into_raw())
        };
        let long = Duration::from_secs(60);
        assert_eq!(by("printf abcd", long).unwrap(), b"abcd");
        assert_eq!(
            by("printf abc", long).unwrap_err().en(),
            "it cannot be drawn"
        );
        let soon = Duration::from_millis(50);
        let late = by("exec sleep 60", soon).unwrap_err();
        assert_eq!(late.en(), "it takes too long to draw");
    }
}
