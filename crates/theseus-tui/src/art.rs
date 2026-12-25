//! The black sail across the moon (docs/tui.html), ported: one brightness field, four renderers
//! that turn it into glyphs written straight into a ratatui [`Buffer`], and five palettes.
//!
//! The scene is a pure function of a point: [`field`] returns the brightness (0–1) at `(x, y)` in
//! world units (x spans 0–1, y grows downward at the same scale) and whether the point is part of
//! the red labyrinth on the sail. The ship is always black; only the moon, its reflection and the
//! stars carry middle tones.

use std::cell::RefCell;
use std::f64::consts::PI;
use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

// ── palettes and colour ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// Three colours carry everything: background, ink, and the red thread. `surface` is the
/// background one step up, for the box; `raised` is two steps up, for what can be pressed and for
/// the row under the cursor; `dim` is ink toward the background, for secondary text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub name: &'static str,
    pub bg: Rgb,
    pub surface: Rgb,
    pub raised: Rgb,
    pub thread: Rgb,
    pub ink: Rgb,
    pub dim: Rgb,
    /// The same six on a terminal of 256 colours, in that order. Written down, not computed: the
    /// nearest colours make Aegean and Minotaur look the same.
    pub indexed: [u8; 6],
}

pub const AEGEAN: Palette = Palette {
    name: "aegean",
    bg: Rgb(0x05, 0x07, 0x0c),
    surface: Rgb(0x10, 0x14, 0x1d),
    raised: Rgb(0x26, 0x2d, 0x3d),
    thread: Rgb(0xe8, 0x35, 0x2f),
    ink: Rgb(0xee, 0xf1, 0xf6),
    dim: Rgb(0x8d, 0x94, 0xa2),
    indexed: [232, 233, 236, 196, 255, 103],
};
pub const LABYRINTH: Palette = Palette {
    name: "labyrinth",
    bg: Rgb(0x0d, 0x0a, 0x06),
    surface: Rgb(0x1c, 0x16, 0x0e),
    raised: Rgb(0x3d, 0x32, 0x21),
    thread: Rgb(0xd0, 0x8a, 0x3c),
    ink: Rgb(0xf1, 0xe6, 0xd2),
    dim: Rgb(0x8d, 0x85, 0x78),
    indexed: [232, 234, 237, 172, 254, 102],
};
pub const MINOTAUR: Palette = Palette {
    name: "minotaur",
    bg: Rgb(0x0e, 0x04, 0x05),
    surface: Rgb(0x1f, 0x0b, 0x0d),
    raised: Rgb(0x44, 0x24, 0x29),
    thread: Rgb(0xff, 0x2d, 0x3f),
    ink: Rgb(0xfb, 0xe9, 0xe3),
    dim: Rgb(0x93, 0x84, 0x81),
    indexed: [232, 233, 236, 197, 255, 138],
};
/// The light palette, for light terminals.
pub const ARIADNE: Palette = Palette {
    name: "ariadne",
    bg: Rgb(0xf4, 0xef, 0xe6),
    surface: Rgb(0xe8, 0xe1, 0xd4),
    raised: Rgb(0xcf, 0xc4, 0xb0),
    thread: Rgb(0xc8, 0x20, 0x2f),
    ink: Rgb(0x16, 0x14, 0x0f),
    dim: Rgb(0x66, 0x63, 0x5c),
    indexed: [255, 254, 251, 160, 233, 241],
};
pub const ATHENA: Palette = Palette {
    name: "athena",
    bg: Rgb(0x09, 0x0c, 0x08),
    surface: Rgb(0x15, 0x1a, 0x13),
    raised: Rgb(0x32, 0x3b, 0x2d),
    thread: Rgb(0xd9, 0xb4, 0x4a),
    ink: Rgb(0xec, 0xef, 0xe4),
    dim: Rgb(0x88, 0x8b, 0x83),
    indexed: [232, 234, 237, 179, 255, 245],
};

/// Aegean first: it is the default.
pub const PALETTES: [Palette; 5] = [AEGEAN, LABYRINTH, MINOTAUR, ARIADNE, ATHENA];

impl Default for Palette {
    fn default() -> Self {
        AEGEAN
    }
}

impl FromStr for Palette {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        PALETTES
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(s))
            .ok_or_else(|| {
                format!("unknown palette {s:?} (aegean, labyrinth, minotaur, ariadne, athena)")
            })
    }
}

impl Palette {
    /// The next palette in [`PALETTES`], wrapping.
    pub fn next(self) -> Palette {
        let at = PALETTES
            .iter()
            .position(|p| p.name == self.name)
            .unwrap_or(0);
        PALETTES[(at + 1) % PALETTES.len()]
    }
}

/// How colours reach the terminal: 24-bit, or the nearest of the xterm 256.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    TrueColor,
    Ansi256,
}

impl ColorMode {
    /// Truecolor when `COLORTERM` says so, the 256-colour approximation otherwise.
    pub fn detect() -> ColorMode {
        match std::env::var("COLORTERM").as_deref() {
            Ok("truecolor" | "24bit") => ColorMode::TrueColor,
            _ => ColorMode::Ansi256,
        }
    }

    pub fn color(self, c: Rgb) -> Color {
        match self {
            ColorMode::TrueColor => Color::Rgb(c.0, c.1, c.2),
            ColorMode::Ansi256 => Color::Indexed(xterm256(c)),
        }
    }
}

/// The xterm-256 colours from 16 up: the 6×6×6 cube, then 24 greys.
pub(crate) fn xterm_rgb(i: u8) -> Rgb {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let i = usize::from(i);
    if i >= 232 {
        let g = (8 + 10 * (i - 232)) as u8;
        Rgb(g, g, g)
    } else {
        let c = i - 16;
        Rgb(LEVELS[c / 36], LEVELS[c / 6 % 6], LEVELS[c % 6])
    }
}

/// A colour in OKLab, where distance follows what the eye sees.
fn oklab(Rgb(r, g, b): Rgb) -> [f64; 3] {
    let lin = |v: u8| {
        let c = f64::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

/// How far apart two colours look.
#[cfg(test)]
pub(crate) fn distance(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (oklab(a), oklab(b));
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

/// The WCAG contrast between two colours, 1 to 21: 4.5 is enough to read by, 3 for a glyph.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let luminance = |Rgb(r, g, b): Rgb| {
        let lin = |v: u8| {
            let c = f64::from(v) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What a terminal colour shows. `None` for one the terminal's own theme decides.
pub fn seen(c: Color) -> Option<Rgb> {
    match c {
        Color::Rgb(r, g, b) => Some(Rgb(r, g, b)),
        Color::Indexed(i @ 16..) => Some(xterm_rgb(i)),
        _ => None,
    }
}

static XTERM_LAB: LazyLock<Vec<(u8, [f64; 3])>> =
    LazyLock::new(|| (16..=255).map(|i| (i, oklab(xterm_rgb(i)))).collect());

/// The xterm-256 colour that looks nearest: least OKLab distance over the cube and the greys.
/// Plain RGB distance turned the Aegean red orange and the Labyrinth cream pink.
pub fn xterm256(c: Rgb) -> u8 {
    let o = oklab(c);
    let d = |p: &[f64; 3]| (0..3).map(|k| (p[k] - o[k]).powi(2)).sum::<f64>();
    XTERM_LAB
        .iter()
        .min_by(|a, b| d(&a.1).total_cmp(&d(&b.1)))
        .map_or(16, |(i, _)| *i)
}

/// `a` moved toward `b` by `k` (0 = a, 1 = b).
pub fn mix(a: Rgb, b: Rgb, k: f64) -> Rgb {
    let m = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * k).round() as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

// ── the scene ───────────────────────────────────────────────────────────────────

/// The horizon, in world units from the top.
pub const HORIZON: f64 = 0.62;
/// The moon: centre x, centre y, radius. It sits half under the horizon.
const MOON: (f64, f64, f64) = (0.5, 0.6, 0.4);
const STERN: [(f64, f64); 7] = [
    (-0.2, -0.02),
    (-0.232, -0.065),
    (-0.25, -0.115),
    (-0.243, -0.158),
    (-0.22, -0.178),
    (-0.198, -0.165),
    (-0.196, -0.145),
];
const PROW: [(f64, f64); 4] = [
    (0.196, -0.03),
    (0.216, -0.075),
    (0.224, -0.112),
    (0.21, -0.13),
];
const CRATERS: [(f64, f64, f64, f64); 5] = [
    (-0.17, -0.2, 0.05, 0.22),
    (0.16, -0.12, 0.04, 0.2),
    (0.07, -0.27, 0.03, 0.16),
    (-0.25, -0.07, 0.035, 0.18),
    (0.26, -0.24, 0.028, 0.16),
];

fn fract(v: f64) -> f64 {
    v - v.floor()
}

/// Sixty stars from a sine hash: `(x, y, n)`.
static STARS: LazyLock<Vec<(f64, f64, f64)>> = LazyLock::new(|| {
    (0..60)
        .map(|n| {
            let n = f64::from(n);
            let a = (n * 12.9898).sin() * 43758.5453;
            let b = (n * 78.233).sin() * 12345.678;
            (fract(a), fract(b) * 0.55, n)
        })
        .collect()
});

/// Genesis builds the ship one part per stage; at 6 (ratified) the moon is full and the
/// labyrinth lights.
pub const STAGE_MAX: u8 = 6;

fn seg_d(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let (vx, vy) = (bx - ax, by - ay);
    let u = (((px - ax) * vx + (py - ay) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
    (px - ax - u * vx).hypot(py - ay - u * vy)
}

fn poly_d(px: f64, py: f64, pts: &[(f64, f64)]) -> f64 {
    pts.windows(2)
        .map(|w| seg_d(px, py, w[0].0, w[0].1, w[1].0, w[1].1))
        .fold(1e9, f64::min)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ship {
    Hull,
    Red,
    Eye,
}

/// A point as the ship has it: from the middle of its deck.
fn aboard(x: f64, y: f64) -> (f64, f64) {
    let k = 0.86;
    let lx = (x - 0.5) / k;
    (lx, (y - (HORIZON - 0.016)) / k + 0.01 * lx)
}

fn ship(x: f64, y: f64, t: f64, st: u8) -> Option<Ship> {
    let (lx, ly) = aboard(x, y);
    if st >= 4 && (lx - 0.178).hypot(ly + 0.018) < 0.009 {
        return Some(Ship::Eye);
    }
    if st >= 1 {
        if (-0.21..=0.21).contains(&lx) {
            let q = (lx / 0.21).powi(2);
            let bot = 0.032 * (1.0 - q) + 0.004;
            let top = -0.045 + 0.012 * q;
            if ly >= top && ly <= bot {
                return Some(Ship::Hull);
            }
        }
        if lx > 0.2 && lx < 0.262 && (ly + 0.002).abs() < 0.012 * (1.0 - (lx - 0.2) / 0.062) {
            return Some(Ship::Hull);
        }
        if poly_d(lx, ly, &STERN) < 0.013 || poly_d(lx, ly, &PROW) < 0.012 {
            return Some(Ship::Hull);
        }
    }
    if st >= 2 {
        // shields
        for n in 0..8 {
            if (lx - (-0.16 + f64::from(n) * 0.046)).hypot((ly + 0.05) * 0.9) < 0.016 {
                return Some(Ship::Hull);
            }
        }
        // oars, swinging
        for n in 0..12 {
            let ox = -0.17 + f64::from(n) * 0.031;
            let sw = 0.012 * (t * 1.6).sin();
            if seg_d(lx, ly, ox, -0.01, ox - 0.05 + sw, 0.075) < 0.0045 {
                return Some(Ship::Hull);
            }
        }
    }
    if st >= 5 {
        // the sail, bellied by the wind; at 6 the labyrinth lights on it
        let (top, bot) = (-0.37, -0.088);
        if ly > top && ly < bot {
            let f = (ly - top) / (bot - top);
            let belly = (PI * f).sin();
            let (xl, xr) = (-0.15 - 0.012 * belly, 0.15 + 0.032 * belly);
            let hem = bot - 0.025 * (PI * lx / 0.3).cos();
            if lx > xl && lx < xr && ly < hem {
                if st >= 6 {
                    let r = (lx - 0.008).hypot(ly + 0.24);
                    if (r - 0.075).abs() < 0.0075 || (r - 0.044).abs() < 0.0068 || r < 0.014 {
                        return Some(Ship::Red);
                    }
                    if (lx - 0.008).abs() < 0.006 && ly > -0.32 && ly < -0.284 {
                        return Some(Ship::Red);
                    }
                    if (ly + 0.24).abs() < 0.006 && lx > 0.05 && lx < 0.083 {
                        return Some(Ship::Red);
                    }
                }
                return Some(Ship::Hull);
            }
        }
    }
    if st >= 3 {
        // mast, yard, rigging
        if lx.abs() < 0.007 && ly > -0.44 && ly < -0.03 {
            return Some(Ship::Hull);
        }
        if (ly + 0.375).abs() < 0.007 && lx.abs() < 0.178 {
            return Some(Ship::Hull);
        }
        if seg_d(lx, ly, 0.0, -0.44, -0.198, -0.165) < 0.0032
            || seg_d(lx, ly, 0.0, -0.44, 0.21, -0.13) < 0.0032
            || seg_d(lx, ly, -0.178, -0.375, -0.2, -0.05) < 0.0028
            || seg_d(lx, ly, 0.178, -0.375, 0.205, -0.045) < 0.0028
        {
            return Some(Ship::Hull);
        }
        if lx.abs() < 0.016 && ly > -0.455 && ly < -0.43 {
            return Some(Ship::Hull);
        }
    }
    None
}

/// Brightness at `(x, y)` (0–1) at time `t`, Genesis stage `stage` (0–6), and whether the point
/// is the red labyrinth.
pub fn field(x: f64, y: f64, t: f64, stage: u8) -> (f64, bool) {
    match ship(x, y, t, stage) {
        Some(Ship::Red) => return (1.0, true),
        Some(Ship::Eye) => return (1.0, false),
        Some(Ship::Hull) => return (0.0, false),
        None => {}
    }
    let full = if stage >= 6 {
        1.0
    } else {
        0.5 + f64::from(stage) * 0.06
    };
    let (mx, my, rad) = MOON;
    if y < HORIZON {
        let r = (x - mx).hypot(y - my);
        if r < rad {
            let mut m = 1.0 - 0.3 * (r / rad).powi(4);
            for (cx, cy, cr, d) in CRATERS {
                let q = (x - mx - cx).hypot(y - my - cy) / cr;
                if q < 1.0 {
                    m -= d * (1.0 - q * q * 0.5);
                }
            }
            return (m * full, false);
        }
        let mut b = 0.42 * (-(r - rad) / 0.022).exp() * full;
        if stage >= 6 {
            for &(sx, sy, n) in STARS.iter() {
                if (sx - mx).hypot(sy - my) < rad + 0.06 {
                    continue;
                }
                if (x - sx).abs() < 0.003 && (y - sy).abs() < 0.003 {
                    b = b.max(0.5 + 0.5 * (t * 0.7 + n).sin());
                }
            }
        }
        return (b, false);
    }
    let dy = y - HORIZON;
    if dy < 0.036 && (x - mx).abs() < rad * (1.05 - dy * 4.0) {
        let g = (x * 140.0 + (x * 23.0 + t).sin() * 3.0 + dy * 300.0 - t * 2.0).sin();
        return (
            if dy < 0.008 || g > -0.55 {
                full
            } else {
                0.3 * full
            },
            false,
        );
    }
    let w = rad * 0.8 * (1.0 - (dy - 0.03) * 2.4);
    if w <= 0.0 {
        return (0.0, false);
    }
    let band = dy * 900.0 / (1.0 + dy * 14.0);
    let rip = (band + 1.4 * (x * 9.0 + band * 0.3 + t * 0.6).sin() - t * 1.1).sin();
    let wid = w * (0.55 + 0.45 * (band * 0.5 + 1.7).sin());
    let lit = if (x - mx).abs() < wid && rip > -0.1 {
        0.95 * full
    } else {
        0.0
    };
    (lit, false)
}

/// [`field`] at a point where it is the same at any time; `None` where the oars swing, a star
/// twinkles or the water runs.
fn still(x: f64, y: f64, stage: u8) -> Option<(f64, bool)> {
    let (lx, ly) = aboard(x, y);
    let oars = (-0.24..0.18).contains(&lx) && (-0.02..0.085).contains(&ly);
    let (mx, _, rad) = MOON;
    let dy = y - HORIZON;
    let moves = match dy < 0.0 {
        true => {
            let near =
                |&(sx, sy, _): &(f64, f64, f64)| (x - sx).abs() < 0.003 && (y - sy).abs() < 0.003;
            stage >= 6 && STARS.iter().any(near)
        }
        false => {
            let path = dy < 0.036 && (x - mx).abs() < rad * (1.05 - dy * 4.0);
            path || (x - mx).abs() < rad * 0.8 * (1.0 - (dy - 0.03) * 2.4)
        }
    };
    (!moves && !oars).then(|| field(x, y, 0.0, stage))
}

// ── renderers ───────────────────────────────────────────────────────────────────

/// How brightness becomes text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Renderer {
    /// `⣿`: 2×4 dots per cell, 4×4 ordered dithering. The default.
    #[default]
    Braille,
    /// `▀▄░▒▓█`: half-cell resolution.
    Block,
    /// `@%#*+=-:.`: for terminals without Unicode.
    Ascii,
    /// `█`: two values only.
    Silhouette,
}

impl FromStr for Renderer {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "braille" => Ok(Renderer::Braille),
            "block" => Ok(Renderer::Block),
            "ascii" => Ok(Renderer::Ascii),
            "silhouette" => Ok(Renderer::Silhouette),
            _ => Err(format!(
                "unknown renderer {s:?} (braille, block, ascii, silhouette)"
            )),
        }
    }
}

impl fmt::Display for Renderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Renderer::Braille => "braille",
            Renderer::Block => "block",
            Renderer::Ascii => "ascii",
            Renderer::Silhouette => "silhouette",
        })
    }
}

const BAYER: [f64; 16] = {
    let order = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    let mut out = [0.0; 16];
    let mut i = 0;
    while i < 16 {
        out[i] = (order[i] as f64 + 0.5) / 16.0;
        i += 1;
    }
    out
};
const DOT: [[u32; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
const RAMP_ASCII: &[u8; 10] = b" .:-=+*#%@";
const RAMP_BLOCK: [char; 5] = [' ', '░', '▒', '▓', '█'];

fn quantize(b: f64) -> usize {
    match b {
        b if b > 0.8 => 4,
        b if b > 0.58 => 3,
        b if b > 0.34 => 2,
        b if b > 0.12 => 1,
        _ => 0,
    }
}

/// Where the scene sits in a cell grid: `(cx, cy)` is the world point at the grid's centre and
/// `s` the world width of one cell (a cell is twice as tall as it is wide).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub cx: f64,
    pub cy: f64,
    pub s: f64,
}

/// The scene in one place and size. Most of it never moves, and is worked out once.
struct Plate {
    of: (Renderer, Camera, (u16, u16), u8),
    /// Row by row.
    cells: Vec<Spot>,
}

enum Spot {
    /// How it looks at any time.
    Still(char, bool),
    /// Its 2×4 points.
    Moves([Point; 8]),
}

#[derive(Clone, Copy)]
enum Point {
    Still(f64, bool),
    Moves(f64, f64),
}

impl Plate {
    fn new(r: Renderer, cam: Camera, (cols, rows): (u16, u16), stage: u8) -> Plate {
        let cell = |col: u16, row: u16| {
            let (c, rw) = (f64::from(col), f64::from(row));
            let points: [Point; 8] = std::array::from_fn(|i| {
                let (fx, fy) = ((i % 2) as f64, (i / 2) as f64);
                let x = cam.cx + (c - f64::from(cols) / 2.0 + (fx + 0.5) / 2.0) * cam.s;
                let y = cam.cy + (rw - f64::from(rows) / 2.0 + (fy + 0.5) / 4.0) * 2.0 * cam.s;
                still(x, y, stage).map_or(Point::Moves(x, y), |(b, red)| Point::Still(b, red))
            });
            match points.iter().all(|p| matches!(p, Point::Still(..))) {
                true => {
                    let (ch, red) = glyph(r, (col, row), &points, 0.0, stage);
                    Spot::Still(ch, red)
                }
                false => Spot::Moves(points),
            }
        };
        Plate {
            of: (r, cam, (cols, rows), stage),
            cells: (0..rows)
                .flat_map(|row| (0..cols).map(move |col| (col, row)))
                .map(|(col, row)| cell(col, row))
                .collect(),
        }
    }
}

/// Cell `(col, row)` with its 2×4 `points` at time `t`: its glyph, and whether it is red.
fn glyph(
    r: Renderer,
    (col, row): (u16, u16),
    points: &[Point; 8],
    t: f64,
    stage: u8,
) -> (char, bool) {
    let mut red = false;
    let ch = shade(r, (col, row), |sx, sy| {
        let (b, rd) = match points[sy * 2 + sx] {
            Point::Still(b, red) => (b, red),
            Point::Moves(x, y) => field(x, y, t, stage),
        };
        red |= rd;
        b
    });
    (ch, red)
}

thread_local! {
    /// The plate of the last frame.
    static PLATE: RefCell<Option<Plate>> = const { RefCell::new(None) };
}

/// The glyph of cell `(col, row)`, whose brightness at each of its 2×4 points `at(x, y)` gives.
pub(crate) fn shade(
    r: Renderer,
    (col, row): (u16, u16),
    mut at: impl FnMut(usize, usize) -> f64,
) -> char {
    let (mut bits, mut top, mut bot) = (0u32, 0.0, 0.0);
    for (sy, dots) in DOT.iter().enumerate() {
        for (sx, dot) in dots.iter().enumerate() {
            let b = at(sx, sy);
            if sy < 2 {
                top += b;
            } else {
                bot += b;
            }
            let threshold =
                BAYER[((usize::from(row) * 4 + sy) % 4) * 4 + (usize::from(col) * 2 + sx) % 4];
            if b > threshold {
                bits |= dot;
            }
        }
    }
    top /= 4.0;
    bot /= 4.0;
    let v = (top + bot) / 2.0;
    let half =
        |gap: f64| ((top - bot).abs() > gap).then_some(if top > bot { '▀' } else { '▄' });
    match r {
        Renderer::Braille if bits == 0 => ' ',
        Renderer::Braille => char::from_u32(0x2800 + bits).unwrap_or(' '),
        Renderer::Block => half(0.4).unwrap_or(RAMP_BLOCK[quantize(v)]),
        Renderer::Ascii => char::from(RAMP_ASCII[((v * 9.4).round() as usize).min(9)]),
        Renderer::Silhouette => half(0.5).unwrap_or(if v > 0.45 { '█' } else { ' ' }),
    }
}

/// The colours a drawing needs, resolved for the terminal once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ink {
    pub bg: Color,
    pub surface: Color,
    /// What can be pressed, and the row under the cursor.
    pub raised: Color,
    pub ink: Color,
    /// Secondary text.
    pub dim: Color,
    pub thread: Color,
}

impl Ink {
    pub fn new(p: Palette, mode: ColorMode) -> Ink {
        let six = [p.bg, p.surface, p.raised, p.thread, p.ink, p.dim];
        let [bg, surface, raised, thread, ink, dim] = match mode {
            ColorMode::TrueColor => six.map(|c| mode.color(c)),
            ColorMode::Ansi256 => p.indexed.map(Color::Indexed),
        };
        Ink {
            bg,
            surface,
            raised,
            ink,
            dim,
            thread,
        }
    }
}

/// Paints the scene over `area` of `buf`.
pub fn draw(buf: &mut Buffer, area: Rect, r: Renderer, cam: Camera, t: f64, stage: u8, ink: Ink) {
    let area = area.intersection(buf.area);
    let size = (area.width, area.height);
    PLATE.with_borrow_mut(|kept| {
        let plate = match kept.take() {
            Some(plate) if plate.of == (r, cam, size, stage) => plate,
            _ => Plate::new(r, cam, size, stage),
        };
        let places = (0..area.height).flat_map(|row| (0..area.width).map(move |col| (col, row)));
        for ((col, row), cell) in places.zip(&plate.cells) {
            let (ch, red) = match cell {
                Spot::Still(ch, red) => (*ch, *red),
                Spot::Moves(points) => glyph(r, (col, row), points, t, stage),
            };
            let fg = if red { ink.thread } else { ink.ink };
            if let Some(cell) = buf.cell_mut((area.x + col, area.y + row)) {
                cell.set_char(ch).set_style(Style::new().fg(fg).bg(ink.bg));
            }
        }
        *kept = Some(plate);
    });
}

// ── the opening scene ────────────────────────────────────────────────────────────

/// Paints the ship, the moon and the sea over `area`, sized so the scene fills its lowest `rows`
/// rows and the sky the rest. Returns the cell just under the middle of the hull, where the
/// thread leaves the ship.
pub fn scene(buf: &mut Buffer, area: Rect, rows: u16, r: Renderer, t: f64, ink: Ink) -> (u16, u16) {
    // From above the moon's top to the end of its wake.
    const TALL: f64 = 0.74;
    const BOTTOM: f64 = 0.79;
    let s = TALL / (2.0 * f64::from(rows));
    let half = f64::from(area.height) / 2.0;
    let cam = Camera {
        cx: 0.5,
        cy: BOTTOM - half * 2.0 * s,
        s,
    };
    draw(buf, area, r, cam, t, STAGE_MAX, ink);
    let hull = ((HORIZON - cam.cy) / (2.0 * s) + half).ceil() as u16;
    (area.x + area.width / 2, area.y + hull.min(area.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hull_is_black_and_the_labyrinth_red() {
        // Mid-hull, just above the waterline.
        assert_eq!(field(0.5, HORIZON - 0.02, 0.0, 6), (0.0, false));
        // The centre of the labyrinth on the sail.
        let (b, red) = field(0.5 + 0.008 * 0.86, HORIZON - 0.016 - 0.24 * 0.86, 0.0, 6);
        assert!(red && b == 1.0);
        // Before ratification there is no labyrinth: the sail is plain black.
        assert_eq!(
            field(0.5 + 0.008 * 0.86, HORIZON - 0.016 - 0.24 * 0.86, 0.0, 5),
            (0.0, false)
        );
    }

    #[test]
    fn what_is_kept_of_the_scene_is_what_it_is_at_any_time() {
        for stage in 0..=STAGE_MAX {
            for i in 0..400 {
                for k in 0..300 {
                    let (x, y) = (f64::from(i) / 250.0 - 0.3, f64::from(k) / 300.0);
                    let Some(kept) = still(x, y, stage) else {
                        continue;
                    };
                    for t in [0.0, 0.7, 1.9, 33.3] {
                        assert_eq!(field(x, y, t, stage), kept, "({x}, {y}) {t} {stage}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_frame_of_the_scene_works_out_only_what_moves() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 120, 26));
        let ink = Ink::new(AEGEAN, ColorMode::TrueColor);
        let area = buf.area;
        scene(&mut buf, area, 22, Renderer::Braille, 0.0, ink);
        let moves = PLATE.with_borrow(|p| {
            let cells = &p.as_ref().unwrap().cells;
            let moves = |c: &&Spot| matches!(c, Spot::Moves(_));
            cells.iter().filter(moves).count()
        });
        assert!((50..900).contains(&moves), "{moves} of {}", 120 * 26);
    }

    #[test]
    fn the_moon_is_bright_and_fills_at_ratification() {
        let lit = field(0.5 - 0.3, 0.45, 0.0, 6).0;
        assert!(lit > 0.6, "{lit}");
        assert!(field(0.5 - 0.3, 0.45, 0.0, 0).0 < lit);
    }

    #[test]
    fn xterm256_keeps_each_palette_s_hues() {
        // The thread stays red and the ink stays neutral, not orange and pink.
        assert_eq!(xterm256(AEGEAN.thread), 196);
        assert_eq!(xterm256(MINOTAUR.thread), 196);
        assert_eq!(xterm256(ARIADNE.thread), 160);
        assert_eq!(xterm256(LABYRINTH.ink), 254);
        assert_eq!(xterm256(AEGEAN.ink), 255);
        // Exact cube and grey colours map to themselves.
        for i in [16, 196, 231, 232, 244, 255] {
            assert_eq!(xterm256(xterm_rgb(i)), i, "{:?}", xterm_rgb(i));
        }
    }

    const MODES: [ColorMode; 2] = [ColorMode::TrueColor, ColorMode::Ansi256];

    /// `p` in `mode` as the eye gets it: bg, surface, raised, thread, ink, dim.
    fn shown(p: Palette, mode: ColorMode) -> [Rgb; 6] {
        let i = Ink::new(p, mode);
        [i.bg, i.surface, i.raised, i.thread, i.ink, i.dim].map(|c| seen(c).unwrap())
    }

    #[test]
    fn every_palette_is_readable() {
        for p in PALETTES {
            for mode in MODES {
                let [bg, surface, raised, thread, ink, dim] = shown(p, mode);
                for (what, a, b, least) in [
                    ("ink on the background", ink, bg, 7.0),
                    ("ink on the box", ink, surface, 7.0),
                    ("ink on a button or the cursor's row", ink, raised, 7.0),
                    ("dim on the background", dim, bg, 4.5),
                    ("dim on the box", dim, surface, 4.5),
                    ("dim is told from ink", dim, ink, 2.0),
                    ("the thread as text", thread, bg, 4.5),
                    ("a red glyph on the box", thread, surface, 3.0),
                    ("a red glyph on the cursor's row", thread, raised, 3.0),
                    ("a button on the background", raised, bg, 1.4),
                    (
                        "the cursor's row and what is only chosen",
                        raised,
                        surface,
                        1.3,
                    ),
                ] {
                    let got = contrast(a, b);
                    let name = p.name;
                    assert!(got >= least, "{what}, {name} {mode:?}: {got:.2} < {least}");
                }
            }
        }
    }

    #[test]
    fn no_two_palettes_look_the_same() {
        for (i, a) in PALETTES.iter().enumerate() {
            for b in &PALETTES[..i] {
                for mode in MODES {
                    let far = shown(*a, mode)
                        .into_iter()
                        .zip(shown(*b, mode))
                        .map(|(x, y)| distance(x, y))
                        .sum::<f64>();
                    let (a, b) = (a.name, b.name);
                    assert!(far >= 0.12, "{a} and {b} {mode:?}: {far:.3}");
                }
            }
        }
    }
}
