//! The globe: the sovereign's World, as it comes to be. Dots stream in from both sides and become
//! a turning globe; each answer brings another stream and lights the land; an agreement sends a
//! wave of light outward (docs/tui-chat.html). Drawn in braille dots, 2×4 to a cell.

use std::f64::consts::PI;
use std::sync::LazyLock;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::art::{ColorMode, Palette, Renderer, mix};

/// Coasts as `lon, lat` pairs, coarse enough for a globe a few dozen dots across.
const COASTS: &[&[i16]] = &[
    // North America, South America, Africa
    &[
        -168, 66, -156, 71, -128, 70, -110, 68, -95, 72, -82, 70, -80, 64, -94, 60, -92, 57, -82,
        55, -79, 51, -77, 62, -65, 59, -56, 52, -66, 49, -61, 46, -70, 43, -75, 38, -81, 31, -80,
        25, -83, 29, -90, 30, -97, 27, -97, 21, -91, 18, -87, 21, -88, 15, -83, 14, -82, 9, -78, 8,
        -85, 10, -95, 16, -105, 20, -110, 27, -117, 32, -124, 41, -124, 48, -134, 57, -150, 60,
        -160, 56, -165, 61,
    ],
    &[
        -78, 8, -72, 12, -62, 10, -51, 4, -44, -2, -35, -6, -39, -15, -41, -22, -48, -26, -54, -34,
        -58, -38, -65, -42, -68, -50, -69, -55, -74, -51, -73, -38, -70, -19, -76, -14, -81, -5,
        -78, 1,
    ],
    &[
        -6, 35, 10, 37, 11, 33, 20, 31, 32, 31, 37, 22, 43, 12, 51, 12, 42, -2, 40, -15, 35, -24,
        32, -29, 26, -34, 18, -34, 12, -17, 13, -6, 9, 1, 9, 4, -8, 4, -17, 14, -16, 22, -10, 30,
    ],
    // Eurasia
    &[
        -9, 37, -9, 43, -2, 44, -4, 48, 3, 51, 8, 54, 12, 54, 20, 55, 24, 59, 30, 60, 22, 61, 24,
        65, 18, 62, 16, 57, 12, 56, 6, 58, 5, 62, 14, 68, 25, 71, 41, 67, 45, 68, 68, 69, 80, 73,
        104, 77, 113, 74, 140, 73, 160, 70, 180, 69, 178, 63, 163, 60, 162, 56, 157, 51, 156, 58,
        143, 59, 135, 55, 141, 52, 135, 44, 129, 41, 129, 35, 126, 35, 125, 39, 118, 39, 122, 37,
        119, 34, 122, 30, 117, 23, 109, 21, 108, 16, 109, 11, 105, 9, 101, 13, 103, 2, 99, 8, 98,
        16, 94, 17, 90, 22, 80, 15, 78, 8, 73, 17, 70, 21, 66, 25, 57, 26, 50, 30, 52, 24, 59, 22,
        52, 16, 43, 13, 35, 28, 35, 36, 27, 37, 28, 41, 40, 41, 38, 47, 30, 45, 28, 42, 23, 40, 22,
        37, 13, 45, 18, 40, 16, 38, 9, 44, 3, 42, -1, 37,
    ],
    // Greenland, Australia
    &[
        -55, 60, -43, 60, -22, 70, -18, 80, -35, 83, -60, 81, -70, 77, -54, 70,
    ],
    &[
        114, -22, 122, -18, 130, -12, 136, -12, 140, -17, 142, -11, 146, -19, 153, -27, 150, -37,
        141, -38, 135, -34, 124, -33, 115, -34,
    ],
    // Britain, Japan, Madagascar, Borneo, Sumatra and Java, New Guinea, New Zealand
    &[-6, 50, 2, 51, -2, 56, -3, 59, -6, 57],
    &[
        130, 31, 140, 35, 142, 42, 146, 44, 140, 45, 138, 38, 131, 35,
    ],
    &[43, -25, 47, -26, 50, -15, 44, -17],
    &[109, 1, 117, 7, 119, 1, 115, -4, 110, -3],
    &[95, 6, 106, -5, 115, -8, 105, -8],
    &[131, -1, 141, -3, 150, -10, 139, -8],
    &[173, -35, 178, -38, 168, -47, 166, -45, 172, -41],
];

/// Land or sea, two degrees to a step: 90 rows from the north, 180 columns from -180°.
static MAP: LazyLock<Vec<bool>> = LazyLock::new(|| {
    let cell = |i: usize| {
        (
            ((i % 180) * 2) as f64 - 179.0,
            89.0 - ((i / 180) * 2) as f64,
        )
    };
    (0..90 * 180)
        .map(|i| {
            let (lon, lat) = cell(i);
            lat < -70.0 || COASTS.iter().any(|c| inside(c, lon, lat))
        })
        .collect()
});

fn inside(coast: &[i16], lon: f64, lat: f64) -> bool {
    let n = coast.len() / 2;
    let at = |i: usize| (f64::from(coast[2 * i]), f64::from(coast[2 * i + 1]));
    let mut on = false;
    for i in 0..n {
        let ((ax, ay), (bx, by)) = (at(i), at((i + n - 1) % n));
        if (ay > lat) != (by > lat) && lon < (bx - ax) * (lat - ay) / (by - ay) + ax {
            on = !on;
        }
    }
    on
}

const BAYER: [f64; 16] = [
    0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
];
const DOT: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

/// How the globe looks at one moment. Times are in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look<'a> {
    /// Radius in dots.
    pub radius: i32,
    /// How far it has turned, in radians.
    pub spin: f64,
    /// Since the dots began to gather.
    pub age: f64,
    /// Since each later stream set out.
    pub streams: &'a [f64],
    /// How bright the land is, 0 to 1.
    pub lit: f64,
    /// Since the agreement.
    pub agreed: Option<f64>,
}

impl Look<'_> {
    /// The dots have all arrived when [`Look::age`] is past this.
    pub const GATHERED: f64 = 2.3;
}

#[derive(Clone, Copy, Default)]
struct Cell {
    sea: u8,
    land: u8,
    fly: u8,
    lands: u8,
    sun: f64,
    glow: f64,
}

enum Dot {
    Sea(f64),
    Land(f64),
    Fly(f64),
}

struct Sky {
    cells: Vec<Cell>,
    cols: i32,
    rows: i32,
}

impl Sky {
    fn dot(&mut self, x: f64, y: f64, d: &Dot) {
        let (x, y) = (x.round() as i32, y.round() as i32);
        if x < 0 || y < 0 || x >= self.cols * 2 || y >= self.rows * 4 {
            return;
        }
        let bit = DOT[(y & 3) as usize][(x & 1) as usize];
        let c = &mut self.cells[((y >> 2) * self.cols + (x >> 1)) as usize];
        match *d {
            Dot::Sea(v) => {
                c.sea |= bit;
                c.glow = c.glow.max(v);
            }
            Dot::Fly(v) => {
                c.fly |= bit;
                c.glow = c.glow.max(v);
            }
            Dot::Land(v) => {
                c.land |= bit;
                c.lands += 1;
                c.sun += v;
            }
        }
    }
}

fn hash(n: usize, k: f64) -> f64 {
    let v = ((n + 1) as f64 * k).sin() * 43758.5453;
    v - v.floor()
}

/// Paints the globe in the middle of `area`, one dot below its top. Only cells that hold a dot
/// are touched.
pub fn draw(
    buf: &mut Buffer,
    area: Rect,
    look: &Look,
    renderer: Renderer,
    palette: Palette,
    mode: ColorMode,
) {
    let area = area.intersection(buf.area);
    let (cols, rows) = (i32::from(area.width), i32::from(area.height));
    if cols == 0 || rows == 0 {
        return;
    }
    let mut sky = Sky {
        cells: vec![Cell::default(); (cols * rows) as usize],
        cols,
        rows,
    };
    paint(&mut sky, look);
    for (i, c) in sky.cells.iter().enumerate() {
        let bits = if c.land != 0 && c.lands > 1 {
            c.land
        } else {
            c.sea | c.fly | c.land
        };
        if bits == 0 {
            continue;
        }
        let k = if c.land != 0 && c.lands > 1 {
            let sun = c.sun / f64::from(c.lands);
            0.3 + 0.7 * (0.25 + 0.75 * sun) * (0.45 + 0.55 * look.lit)
        } else if c.fly != 0 {
            0.25 + 0.7 * c.glow
        } else {
            0.12 + 0.45 * c.glow
        };
        // sixteen steps: enough for the eye, and few cells change from frame to frame
        let k = (k.clamp(0.0, 1.0) * 16.0).round() / 16.0;
        let ch = match renderer {
            Renderer::Braille => char::from_u32(0x2800 + u32::from(bits)).unwrap_or(' '),
            Renderer::Ascii => {
                let ramp = b" .:-=+*#%@";
                char::from(
                    ramp[((k * bits.count_ones() as f64 / 8.0 * 9.0).ceil() as usize).min(9)],
                )
            }
            Renderer::Block | Renderer::Silhouette => match bits.count_ones() {
                0..=2 => '░',
                3..=5 => '▒',
                _ if c.land == 0 => '▒',
                _ => '█',
            },
        };
        let at = (
            area.x + (i as i32 % cols) as u16,
            area.y + (i as i32 / cols) as u16,
        );
        if let Some(cell) = buf.cell_mut(at) {
            let fg = mode.color(mix(palette.bg, palette.ink, k));
            cell.set_char(ch)
                .set_style(Style::new().fg(fg).bg(mode.color(palette.bg)));
        }
    }
}

fn paint(sky: &mut Sky, look: &Look) {
    let r = f64::from(look.radius);
    let (w, h) = (f64::from(sky.cols * 2), f64::from(sky.rows * 4));
    let (cx, cy) = (f64::from(sky.cols), r + 1.0);
    for n in 0..70 {
        let (x, y) = (
            (hash(n, 12.9898) * w).floor(),
            (hash(n, 78.233) * h).floor(),
        );
        if (x - cx).hypot(y - cy) > r + 6.0 {
            sky.dot(
                x,
                y,
                &Dot::Sea(0.3 + 0.3 * (look.spin * 5.0 + n as f64).sin()),
            );
        }
    }
    // from a side of the screen to its place at `(x, y)`, bending into the turn of the globe,
    // with a tail
    let fly = |sky: &mut Sky, n: usize, x: f64, y: f64, go: f64| {
        let right = hash(n, 39.425) >= 0.5;
        let (sx, bend) = if right {
            (w, r * 0.45)
        } else {
            (0.0, r * -0.45)
        };
        let sy = cy + (hash(n, 93.989) - 0.5) * r * 1.5;
        for k in 0..3 {
            let u = go - f64::from(k) * 0.035;
            if u <= 0.0 {
                break;
            }
            let e = 1.0 - (1.0 - u).powi(3);
            let (hx, hy) = (cx + x, cy + y);
            sky.dot(
                sx + (hx - sx) * e,
                sy + (hy - sy) * e + (u * PI).sin() * bend,
                &Dot::Fly(0.95 - f64::from(k) * 0.3),
            );
        }
    };
    let (sn, ct) = 0.32f64.sin_cos();
    let mut n = 0;
    for dy in -look.radius..=look.radius {
        for dx in -look.radius..=look.radius {
            let (x, y) = (f64::from(dx), f64::from(dy));
            let d2 = x * x + y * y;
            if d2 > r * r + 8.0 {
                continue;
            }
            n += 1;
            for since in look.streams {
                let go = since - hash(n, 78.233) * 0.7;
                if go > 0.0 && go < 1.0 && hash(n, 12.9898) < 0.3 {
                    fly(sky, n, x, y, go);
                }
            }
            let go = (look.age - hash(n, 78.233) * 1.2) / 1.1;
            if go <= 0.0 {
                continue;
            }
            if go < 1.0 {
                fly(sky, n, x, y, go);
                continue;
            }
            let (nx, ny) = ((x / r).clamp(-1.0, 1.0), (-y / r).clamp(-1.0, 1.0));
            let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
            let lat = (nx * sn + ny * ct).clamp(-1.0, 1.0).asin().to_degrees();
            let lon = ((nx * ct - ny * sn).atan2(nz) + look.spin).to_degrees();
            let row = (((90.0 - lat) / 2.0) as usize).min(89);
            let col = (((lon + 180.0).rem_euclid(360.0) / 2.0) as usize).min(179);
            let sun = (-0.5 * nx + 0.45 * ny + 0.74 * nz).max(0.0);
            let (px, py) = (cx + x, cy + y);
            let threshold = (BAYER[((py as usize) & 3) * 4 + ((px as usize) & 3)] + 0.5) / 16.0;
            if MAP[row * 180 + col] {
                if 0.72 + 0.4 * sun > threshold {
                    sky.dot(px, py, &Dot::Land(sun));
                }
            } else if d2 > (r - 1.0).powi(2) {
                sky.dot(px, py, &Dot::Sea(0.5 + 0.4 * sun));
            } else if 0.3 + 0.32 * sun > threshold {
                sky.dot(px, py, &Dot::Sea(0.12 + 0.3 * sun));
            }
        }
    }
    // the agreement: two waves of light run outward
    for lag in [0.9, 1.25] {
        let q = look.agreed.map_or(0.0, |a| (a - lag) / 1.6);
        if q <= 0.0 || q >= 1.0 {
            continue;
        }
        let out = r + 3.0 + q * w * 0.45;
        for a in (0..720).filter(|a| hash(*a, 91.7) > q * 0.8) {
            let (sin, cos) = (a as f64 * PI / 360.0).sin_cos();
            sky.dot(cx + cos * out, cy + sin * out, &Dot::Fly(1.0 - q));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::AEGEAN;

    fn land(lon: f64, lat: f64) -> bool {
        MAP[((90.0 - lat) / 2.0) as usize * 180 + ((lon + 180.0) / 2.0) as usize]
    }

    #[test]
    fn the_map_knows_land_from_sea() {
        for (lon, lat) in [(20.0, 0.0), (-100.0, 45.0), (100.0, 60.0), (134.0, -25.0)] {
            assert!(land(lon, lat), "{lon} {lat}");
        }
        for (lon, lat) in [(-30.0, 30.0), (-150.0, 0.0), (75.0, -30.0), (18.0, 36.0)] {
            assert!(!land(lon, lat), "{lon} {lat}");
        }
    }

    fn dots(look: &Look, area: Rect) -> usize {
        let mut buf = Buffer::empty(area);
        draw(
            &mut buf,
            area,
            look,
            Renderer::Braille,
            AEGEAN,
            ColorMode::TrueColor,
        );
        let bits = |s: &str| {
            s.chars()
                .next()
                .map_or(0, |c| (c as u32).saturating_sub(0x2800))
        };
        let dots = |s: &str| {
            if s == " " {
                0
            } else {
                bits(s).count_ones() as usize
            }
        };
        buf.content().iter().map(|c| dots(c.symbol())).sum()
    }

    #[test]
    fn it_gathers_into_a_dense_globe_and_stays_in_its_area() {
        let area = Rect::new(0, 0, 100, 22);
        let look = |age| Look {
            radius: 41,
            spin: 0.35,
            age,
            streams: &[],
            lit: 1.0,
            agreed: None,
        };
        let (none, whole) = (dots(&look(0.0), area), dots(&look(Look::GATHERED), area));
        // only stars before it gathers; half of the disc's dots or more once it is whole
        assert!(none <= 70, "{none}");
        assert!(whole as f64 > PI * 41.0 * 41.0 * 0.5, "{whole}");
        for (w, h, radius) in [(1, 1, 3), (40, 8, 60), (100, 22, 1)] {
            let small = Look {
                radius,
                agreed: Some(1.5),
                streams: &[0.5],
                ..look(1.0)
            };
            dots(&small, Rect::new(0, 0, w, h));
        }
    }
}
