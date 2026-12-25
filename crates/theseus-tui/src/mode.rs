//! How the autonomy mode looks. It is always beside the box, by name and in a colour of its own:
//! ask teal, pilot plain ink, auto amber, yolo magenta. None is near a palette's thread, which
//! means "act now" and nothing else: where the thread is bronze or gold, auto is blue.

use ratatui::style::{Modifier, Style};
use theseus_ledger::Mode;

use crate::art::{ColorMode, Palette, Rgb};

/// Teal, amber or blue, and magenta on `palette`'s surface; pilot is its ink.
pub(crate) fn rgb(palette: Palette, mode: Mode) -> Rgb {
    let (ask, auto, yolo) = match palette.name {
        // light: deep shades
        "ariadne" => (
            Rgb(0x00, 0x66, 0x6b),
            Rgb(0x7a, 0x52, 0x00),
            Rgb(0x9c, 0x1a, 0xa6),
        ),
        // a bronze thread: amber would read as "act now", so auto is blue
        "labyrinth" => (
            Rgb(0x4f, 0xc4, 0xb8),
            Rgb(0x7a, 0xa2, 0xff),
            Rgb(0xf0, 0x6b, 0xe8),
        ),
        // a gold thread: blue for the same reason
        "athena" => (
            Rgb(0x4f, 0xc4, 0xb8),
            Rgb(0x7a, 0xa2, 0xff),
            Rgb(0xf0, 0x6b, 0xe8),
        ),
        // a warm red thread and a wine surface: magenta leans to violet
        "minotaur" => (
            Rgb(0x4f, 0xc4, 0xb8),
            Rgb(0xff, 0xc1, 0x4d),
            Rgb(0xe0, 0x7b, 0xff),
        ),
        _ => (
            Rgb(0x4f, 0xc4, 0xb8),
            Rgb(0xff, 0xb3, 0x47),
            Rgb(0xf0, 0x6b, 0xe8),
        ),
    };
    match mode {
        Mode::Ask => ask,
        Mode::Pilot => palette.ink,
        Mode::Auto => auto,
        Mode::Yolo => yolo,
    }
}

/// The mode's name on the box.
pub(crate) fn style(palette: Palette, colors: ColorMode, mode: Mode) -> Style {
    Style::new()
        .fg(colors.color(rgb(palette, mode)))
        .bg(colors.color(palette.surface))
        .add_modifier(Modifier::BOLD)
}

/// What the box says beside the name.
pub(crate) fn word(mode: Mode) -> &'static str {
    match mode {
        Mode::Ask => "asks first",
        Mode::Pilot => "asks outside your goals",
        Mode::Auto => "sends work out by itself",
        Mode::Yolo => "starts work by itself",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::{PALETTES, distance, xterm_rgb, xterm256};

    fn luminance(Rgb(r, g, b): Rgb) -> f64 {
        let lin = |v: u8| {
            let c = f64::from(v) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Every mode reads on the box (WCAG AA) and is told apart from the others and from the red
    /// thread, in every palette, in 24 bits and in 256 colours.
    #[test]
    fn every_mode_is_readable_and_its_own_in_every_palette() {
        for p in PALETTES {
            for mode in [ColorMode::TrueColor, ColorMode::Ansi256] {
                let seen = |c: Rgb| match mode {
                    ColorMode::TrueColor => c,
                    ColorMode::Ansi256 => xterm_rgb(xterm256(c)),
                };
                let mut others = vec![("the thread", seen(p.thread))];
                for m in Mode::ALL {
                    let c = seen(rgb(p, m));
                    let read = contrast(c, seen(p.surface));
                    assert!(read >= 4.5, "{m} on {} {mode:?}: {read:.2}", p.name);
                    for (name, other) in &others {
                        let apart = distance(c, *other);
                        assert!(
                            apart >= 0.1,
                            "{m} is near {name} on {} {mode:?}: {apart:.3}",
                            p.name
                        );
                    }
                    others.push((m.as_str(), c));
                }
            }
        }
    }
}
