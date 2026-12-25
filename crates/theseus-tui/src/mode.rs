//! How the autonomy mode looks. It is always beside the box, by name and in a colour of its own:
//! ask teal, pilot plain ink, auto amber, yolo magenta. None is near a palette's thread, which
//! means "act now" and nothing else: where the thread is bronze or gold, auto is blue.

use ratatui::style::{Modifier, Style};
use theseus_ledger::Mode;

use crate::art::{ColorMode, Ink, Palette, Rgb};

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
    let ink = Ink::new(palette, colors);
    let name = match mode {
        Mode::Pilot => ink.ink,
        _ => colors.color(rgb(palette, mode)),
    };
    Style::new()
        .fg(name)
        .bg(ink.surface)
        .add_modifier(Modifier::BOLD)
}

/// What the box says beside the name.
pub(crate) fn word(mode: Mode) -> &'static str {
    match mode {
        Mode::Ask => "you start every piece",
        Mode::Pilot => "you start work, its parts follow",
        Mode::Auto => "as pilot, with fewer questions",
        Mode::Yolo => "starts work by itself",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::{PALETTES, contrast, distance, seen};

    /// Every mode reads on the box (WCAG AA) and is told apart from the others and from the red
    /// thread, in every palette, in 24 bits and in 256 colours.
    #[test]
    fn every_mode_is_readable_and_its_own_in_every_palette() {
        for p in PALETTES {
            for mode in [ColorMode::TrueColor, ColorMode::Ansi256] {
                let ink = Ink::new(p, mode);
                let mut others = vec![("the thread", seen(ink.thread).unwrap())];
                for m in Mode::ALL {
                    let look = style(p, mode, m);
                    let c = look.fg.and_then(seen).unwrap();
                    let read = contrast(c, look.bg.and_then(seen).unwrap());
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
