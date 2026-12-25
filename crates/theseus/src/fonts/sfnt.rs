//! Font files, as far as spacing needs them: how wide a letter is and how high a line, and
//! D2Coding made over so that a Korean letter fills two cells of another font.
//!
//! Every read is checked, for the files are whatever lies in a font folder: one that is not as
//! it should be gives `None`.

use std::collections::BTreeMap;

type Tag = [u8; 4];

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn i16_at(b: &[u8], at: usize) -> Option<i16> {
    u16_at(b, at).map(u16::cast_signed)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn put16(b: &mut [u8], at: usize, n: u16) -> Option<()> {
    b.get_mut(at..at + 2)?.copy_from_slice(&n.to_be_bytes());
    Some(())
}

fn put32(b: &mut [u8], at: usize, n: u32) -> Option<()> {
    b.get_mut(at..at + 4)?.copy_from_slice(&n.to_be_bytes());
    Some(())
}

/// One font of a file.
pub(super) struct Sfnt<'a> {
    tables: BTreeMap<Tag, &'a [u8]>,
}

/// Lengths of a font for terminals, in its letter size (em).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Cell {
    pub(super) width: f64,
    /// Above and below the line the letters stand on.
    pub(super) up: f64,
    pub(super) down: f64,
}

impl<'a> Sfnt<'a> {
    /// The font at `index` of a collection, or the only one.
    pub(super) fn open(file: &'a [u8], index: usize) -> Option<Sfnt<'a>> {
        let at = match file.get(..4)? {
            b"ttcf" => u32_at(file, 12 + 4 * index)? as usize,
            _ => 0,
        };
        let count = usize::from(u16_at(file, at + 4)?);
        let tables = (0..count).map(|n| {
            let row = file.get(at + 12 + 16 * n..at + 28 + 16 * n)?;
            let (from, len) = (u32_at(row, 8)? as usize, u32_at(row, 12)? as usize);
            Some((
                row[..4].try_into().ok()?,
                file.get(from..from.checked_add(len)?)?,
            ))
        });
        Some(Sfnt {
            tables: tables.collect::<Option<_>>()?,
        })
    }

    fn table(&self, tag: &Tag) -> Option<&'a [u8]> {
        self.tables.get(tag).copied()
    }

    fn em(&self) -> Option<f64> {
        let em = u16_at(self.table(b"head")?, 18)?;
        (em > 0).then_some(f64::from(em))
    }

    fn glyph(&self, c: char) -> Option<u16> {
        let (cmap, c) = (self.table(b"cmap")?, u32::from(c));
        let subtables = (0..usize::from(u16_at(cmap, 2)?)).filter_map(|n| {
            let at = u32_at(cmap, 8 + 8 * n)? as usize;
            cmap.get(at..)
        });
        subtables
            .filter_map(|t| match u16_at(t, 0)? {
                4 => segment(t, c),
                12 => (0..(u32_at(t, 12)? as usize).min(t.len() / 12)).find_map(|n| {
                    let at = 16 + 12 * n;
                    let (first, last) = (u32_at(t, at)?, u32_at(t, at + 4)?);
                    let glyph = u32_at(t, at + 8)?;
                    let id = glyph.checked_add(c.checked_sub(first)?)?;
                    (c <= last).then_some(u16::try_from(id).ok()?)
                }),
                _ => None,
            })
            .find(|id| *id != 0)
    }

    /// How far `c` moves the pen.
    pub(super) fn advance(&self, c: char) -> Option<f64> {
        let wide = usize::from(u16_at(self.table(b"hhea")?, 34)?);
        let at = usize::from(self.glyph(c)?).min(wide.checked_sub(1)?);
        Some(f64::from(u16_at(self.table(b"hmtx")?, 4 * at)?) / self.em()?)
    }

    /// `None`, too, when its letters are not all as wide as each other.
    pub(super) fn cell(&self) -> Option<Cell> {
        let (width, em) = (self.advance('M')?, self.em()?);
        if width <= 0.0 || (self.advance('i')? - width).abs() > 0.001 {
            return None;
        }
        let (hhea, os2) = (self.table(b"hhea")?, self.table(b"OS/2"));
        let (mut up, mut down) = (i16_at(hhea, 4)?, i16_at(hhea, 6)?);
        if (up, down) == (0, 0) {
            (up, down) = (i16_at(os2?, 68)?, i16_at(os2?, 70)?);
        }
        Some(Cell {
            width,
            up: f64::from(up) / em,
            down: -f64::from(down) / em,
        })
    }

    /// A line of the `name` table, as programs for Windows and Linux read it.
    fn name(&self, id: u16) -> Option<String> {
        let t = self.table(b"name")?;
        let texts = usize::from(u16_at(t, 4)?);
        let row = (0..usize::from(u16_at(t, 2)?))
            .map(|n| 6 + 12 * n)
            .find(|r| {
                [(0, 3), (2, 1), (4, 0x409), (6, id)]
                    .iter()
                    .all(|(at, is)| u16_at(t, r + at) == Some(*is))
            })?;
        let from = texts + usize::from(u16_at(t, row + 10)?);
        let text = t.get(from..from + usize::from(u16_at(t, row + 8)?))?;
        let units = text
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c));
        Some(String::from_utf16_lossy(&units.collect::<Vec<_>>()))
    }
}

/// `c` in a table of segments, format 4.
fn segment(t: &[u8], c: u32) -> Option<u16> {
    let c = u16::try_from(c).ok()?;
    let twice = usize::from(u16_at(t, 6)?);
    let n = (0..twice / 2).find(|n| u16_at(t, 14 + 2 * n).is_some_and(|end| end >= c))?;
    let column = |k: usize| 16 + k * twice + 2 * n;
    let (first, delta) = (u16_at(t, column(1))?, u16_at(t, column(2))?);
    let offset = usize::from(u16_at(t, column(3))?);
    let into = usize::from(c.checked_sub(first)?);
    let id = match offset {
        0 => c,
        _ => match u16_at(t, column(3) + offset + 2 * into)? {
            0 => return None,
            id => id,
        },
    };
    Some(id.wrapping_add(delta))
}

/// How D2Coding is made over: so many times as wide and as high, and moved up by `lift` of the
/// letter size (down, when it is negative).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fit {
    pub(super) wide: f64,
    pub(super) high: f64,
    pub(super) lift: f64,
}

/// How far D2Coding's Korean letters reach above and below the line.
const TOP: f64 = 0.80;
const BOTTOM: f64 = 0.155;

impl Fit {
    /// A Korean letter of D2Coding is one em wide: it becomes two cells, and as much higher as
    /// the line has room for. Terminals cut off what does not fit, and 첨 without its top is 점.
    pub(super) fn into(cell: Cell) -> Fit {
        let wide = 2.0 * cell.width;
        let high = wide.min((cell.up + cell.down) / (TOP + BOTTOM));
        Fit {
            wide,
            high,
            lift: (cell.up - high * TOP).min(0.0),
        }
    }

    fn x(&self, x: f64) -> i16 {
        (x * self.wide).round() as i16
    }

    fn y(&self, y: f64, em: f64) -> i16 {
        (y * self.high + self.lift * em).round() as i16
    }
}

/// `font`, one TrueType font, made over to `fit` and called `family`. Its instructions for coarse
/// screens go, for they were written for the old shapes; whose work it is and its licence stay.
pub(super) fn made_over(font: &[u8], fit: &Fit, family: &str) -> Option<Vec<u8>> {
    let old = Sfnt::open(font, 0)?;
    let em = old.em()?;
    let mut head = old.table(b"head")?.to_vec();
    let (loca, glyf) = (old.table(b"loca")?, old.table(b"glyf")?);
    let long = i16_at(&head, 50)? != 0;
    let place = |n: usize| match long {
        true => u32_at(loca, 4 * n).map(|at| at as usize),
        false => u16_at(loca, 2 * n).map(|at| 2 * usize::from(at)),
    };
    let (mut shapes, mut places) = (Vec::with_capacity(glyf.len()), Vec::new());
    for n in 0..usize::from(u16_at(old.table(b"maxp")?, 4)?) {
        places.extend(u32::try_from(shapes.len()).ok()?.to_be_bytes());
        let shape = glyf.get(place(n)?..place(n + 1)?)?;
        if !shape.is_empty() {
            shape_over(shape, fit, em, &mut shapes)?;
            shapes.resize(shapes.len().next_multiple_of(4), 0);
        }
    }
    places.extend(u32::try_from(shapes.len()).ok()?.to_be_bytes());

    put32(&mut head, 8, 0)?;
    for at in [36, 40] {
        let x = fit.x(f64::from(i16_at(&head, at)?));
        let y = fit.y(f64::from(i16_at(&head, at + 2)?), em);
        put16(&mut head, at, x.cast_unsigned())?;
        put16(&mut head, at + 2, y.cast_unsigned())?;
    }
    put16(&mut head, 50, 1)?;
    let mut hhea = old.table(b"hhea")?.to_vec();
    let mut hmtx = old.table(b"hmtx")?.to_vec();
    let mut os2 = old.table(b"OS/2")?.to_vec();
    let wider = |b: &mut Vec<u8>, at: usize| -> Option<()> {
        let x = fit.x(f64::from(i16_at(b, at)?));
        put16(b, at, x.cast_unsigned())
    };
    wider(&mut hhea, 10)?;
    wider(&mut os2, 2)?;
    // widths and left edges, all of them distances along the line
    for at in (0..hmtx.len() / 2).map(|n| 2 * n) {
        wider(&mut hmtx, at)?;
    }
    let name = names(&old, family)?;
    let mut tables: Vec<(Tag, Vec<u8>)> = vec![
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"OS/2", os2),
        (*b"glyf", shapes),
        (*b"loca", places),
        (*b"name", name),
    ];
    for tag in [b"cmap", b"maxp", b"post", b"GSUB"] {
        tables.extend(old.table(tag).map(|t| (*tag, t.to_vec())));
    }
    file(tables)
}

/// One outline, or a glyph put together from others.
fn shape_over(shape: &[u8], fit: &Fit, em: f64, out: &mut Vec<u8>) -> Option<()> {
    let contours = i16_at(shape, 0)?;
    if contours < 0 {
        out.extend(contours.to_be_bytes());
        for at in [2, 6] {
            let (x, y) = (i16_at(shape, at)?, i16_at(shape, at + 2)?);
            out.extend(fit.x(x.into()).to_be_bytes());
            out.extend(fit.y(y.into(), em).to_be_bytes());
        }
        return parts_over(shape, fit, out);
    }
    let contours = usize::from(contours.cast_unsigned());
    let ends = shape.get(10..10 + 2 * contours)?;
    let points = match contours {
        0 => 0,
        n => usize::from(u16_at(ends, 2 * n - 2)?) + 1,
    };
    let mut at = 10 + 2 * contours;
    at += 2 + usize::from(u16_at(shape, at)?);
    let mut flags = Vec::with_capacity(points);
    while flags.len() < points {
        let flag = *shape.get(at)?;
        at += 1;
        let mut times = 1;
        if flag & 8 != 0 {
            times += usize::from(*shape.get(at)?);
            at += 1;
        }
        flags.extend(std::iter::repeat_n(flag, times));
    }
    flags.truncate(points);
    let mut along = |short: u8, same: u8| -> Option<Vec<f64>> {
        let mut now = 0i32;
        let read = flags.iter().map(|flag| {
            now += match (flag & short != 0, flag & same != 0) {
                (true, plus) => {
                    let d = i32::from(*shape.get(at)?);
                    at += 1;
                    if plus { d } else { -d }
                }
                (false, true) => 0,
                (false, false) => {
                    at += 2;
                    i32::from(i16_at(shape, at - 2)?)
                }
            };
            Some(f64::from(now))
        });
        read.collect()
    };
    let xs: Vec<i16> = along(2, 16)?.into_iter().map(|x| fit.x(x)).collect();
    let ys: Vec<i16> = along(4, 32)?.into_iter().map(|y| fit.y(y, em)).collect();
    let edge = |v: Option<&i16>| v.copied().unwrap_or(0).to_be_bytes();
    out.extend((contours as u16).to_be_bytes());
    for edges in [
        edge(xs.iter().min()),
        edge(ys.iter().min()),
        edge(xs.iter().max()),
        edge(ys.iter().max()),
    ] {
        out.extend(edges);
    }
    out.extend(ends);
    out.extend([0, 0]);
    // on the curve or not, and whether outlines overlap, stay as they were
    let mut marks: Vec<u8> = flags.iter().map(|f| f & 0x41).collect();
    let mut moves = Vec::new();
    for (all, short, same) in [(&xs, 2, 16), (&ys, 4, 32)] {
        let mut last = 0i16;
        for (mark, now) in marks.iter_mut().zip(all) {
            let by = i32::from(*now) - i32::from(last);
            last = *now;
            match (by, u8::try_from(by.abs())) {
                (0, _) => *mark |= same,
                (_, Ok(few)) => {
                    *mark |= short | if by > 0 { same } else { 0 };
                    moves.push(few);
                }
                _ => moves.extend(i16::try_from(by).ok()?.to_be_bytes()),
            }
        }
    }
    let mut rest = marks.as_slice();
    while let Some(mark) = rest.first() {
        let run = rest.iter().take(256).take_while(|m| *m == mark).count();
        match run {
            1 => out.push(*mark),
            _ => out.extend([mark | 8, (run - 1) as u8]),
        }
        rest = &rest[run..];
    }
    out.extend(moves);
    Some(())
}

/// The parts of a glyph put together from others: each has been made over by itself, so only the
/// distance between them grows.
fn parts_over(shape: &[u8], fit: &Fit, out: &mut Vec<u8>) -> Option<()> {
    let mut at = 10;
    loop {
        let flags = u16_at(shape, at)?;
        let (words, distances) = (flags & 1 != 0, flags & 2 != 0);
        // the offsets as words, and no instructions behind them
        let new = (flags | u16::from(distances)) & !0x100;
        out.extend(new.to_be_bytes());
        out.extend(shape.get(at + 2..at + 4)?);
        at += 4;
        let args = shape.get(at..at + if words { 4 } else { 2 })?;
        at += args.len();
        if distances {
            let (x, y) = match words {
                true => (i16_at(args, 0)?, i16_at(args, 2)?),
                false => (
                    i16::from(args[0].cast_signed()),
                    i16::from(args[1].cast_signed()),
                ),
            };
            let y = (f64::from(y) * fit.high).round() as i16;
            out.extend(fit.x(x.into()).to_be_bytes());
            out.extend(y.to_be_bytes());
        } else {
            out.extend(args);
        }
        let turned = match flags {
            f if f & 0x08 != 0 => 2,
            f if f & 0x40 != 0 => 4,
            f if f & 0x80 != 0 => 8,
            _ => 0,
        };
        out.extend(shape.get(at..at + turned)?);
        at += turned;
        if flags & 0x20 == 0 {
            return Some(());
        }
    }
}

/// The `name` table: its own name, and whose work it is. The licence wants another name for
/// what is not the original any more.
fn names(old: &Sfnt, family: &str) -> Option<Vec<u8>> {
    let style = old.name(2)?;
    let whole = format!("{family} {style}");
    let from = format!("{} {}", old.name(1)?, old.name(5)?);
    let one_word: String = whole
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(60)
        .collect();
    let lines = [
        (0, old.name(0)?),
        (1, family.to_owned()),
        (2, style),
        (3, format!("{whole}; {from}")),
        (4, whole),
        (5, "Version 1.0".to_owned()),
        (6, one_word),
        (
            10,
            format!("Made by Theseus from {from}: letters widened to two cells of a terminal"),
        ),
        (13, old.name(13)?),
        (14, old.name(14)?),
    ];
    let (mut rows, mut texts) = (Vec::new(), Vec::new());
    for (id, line) in &lines {
        let text: Vec<u8> = line.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let (len, at) = (
            u16::try_from(text.len()).ok()?,
            u16::try_from(texts.len()).ok()?,
        );
        for n in [3, 1, 0x409, *id, len, at] {
            rows.extend(n.to_be_bytes());
        }
        texts.extend(text);
    }
    let count = lines.len() as u16;
    let mut out: Vec<u8> = [0, count, 6 + 12 * count]
        .iter()
        .flat_map(|n| n.to_be_bytes())
        .collect();
    out.extend(rows);
    out.extend(texts);
    Some(out)
}

fn sum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, c| {
        let mut word = [0; 4];
        word[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

pub(super) fn file(mut tables: Vec<(Tag, Vec<u8>)>) -> Option<Vec<u8>> {
    tables.sort();
    let count = tables.len() as u16;
    let power = count.ilog2() as u16;
    let mut out = vec![0, 1, 0, 0];
    for n in [count, 16 << power, power, 16 * count - (16 << power)] {
        out.extend(n.to_be_bytes());
    }
    let mut at = 12 + 16 * tables.len();
    let mut adjust = 0;
    for (tag, bytes) in &tables {
        if tag == b"head" {
            adjust = at + 8;
        }
        out.extend(tag);
        for n in [
            sum(bytes),
            u32::try_from(at).ok()?,
            u32::try_from(bytes.len()).ok()?,
        ] {
            out.extend(n.to_be_bytes());
        }
        at += bytes.len().next_multiple_of(4);
    }
    for (_, bytes) in &tables {
        out.extend(bytes);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let whole = 0xB1B0_AFBAu32.wrapping_sub(sum(&out));
    put32(&mut out, adjust, whole)?;
    Some(out)
}
