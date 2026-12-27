//! Fonts for the terminal Theseus is read in. A program cannot choose the font of its terminal,
//! but terminals look for a character their own font lacks among the fonts that are installed. So
//! Theseus checks that each character it shows is in one of them, and installs the few that are
//! missing: pinned files of two free fonts, checked against their SHA-256 before anything is
//! written, into the person's own font folder.
//!
//! A Korean letter takes two columns, which are wider than the letter in most fonts, so Korean
//! looks spaced out ([`spacing`]). A font made to fit mends that, and one change to the settings
//! of the terminal or of fontconfig, made only when the person has seen it and picked it
//! ([`mend`]).
//!
//! `theseus fonts` says how it stands and `theseus fonts install` does it, from `install.sh` too.
//! On the bridge it is `/fonts`, the line on the opening screen and a card ([`crate::helm`]).

mod config;
mod fetch;
mod install;
mod look;
mod machine;
mod mend;
mod sfnt;
mod spacing;

use clap::Subcommand;

use crate::print::{say, show};

pub use install::{FROM_LINE, install, note, settled};
pub use look::{How, Lack, Why, elsewhere, look, peek, report};
pub use machine::{Machine, Place};
#[cfg(test)]
pub(crate) use mend::set_from;
pub use mend::{TOOK_BACK, is_set, plan, set, undo};
pub use spacing::loose;

/// A file as it is published, at one version.
#[derive(Clone, Copy)]
pub struct File {
    /// Its name in the font folder.
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: usize,
}

#[derive(Clone, Copy)]
pub struct Font {
    pub name: &'static str,
    pub version: &'static str,
    pub file: File,
    /// The SIL Open Font License, with the names of those who made the font. It stays beside it.
    pub licence: File,
    /// Where a person gets it by hand.
    pub page: &'static str,
}

/// Korean text, the signs, lines and blocks, each exactly one or two cells wide.
pub static D2CODING: Font = Font {
    name: "D2Coding",
    version: "1.4.0",
    file: File {
        name: "D2Coding-Regular.ttf",
        url: "https://raw.githubusercontent.com/naver/d2-coding-font/b0dc372e28d7abdba7f3cba854855ceffbd490a8/fonts/ttf/D2Coding-Regular.ttf",
        sha256: "d5f2b6bf5b1826cfbf3734c70582f0cd42ea2e1d6c2636ae681b612bc9c5682f",
        bytes: 4_119_796,
    },
    licence: File {
        name: "D2Coding-OFL.txt",
        url: "https://raw.githubusercontent.com/naver/d2-coding-font/b0dc372e28d7abdba7f3cba854855ceffbd490a8/OFL.txt",
        sha256: "1807e8dec4d65f474cbf9be39f5e2254ecb81702babc320749e272ea66ffcc69",
        bytes: 4511,
    },
    page: "https://github.com/naver/d2-coding-font/releases",
};

/// Its bold letters, for the font that is made from it ([`mend`]).
static D2CODING_BOLD: File = File {
    name: "D2Coding-Bold.ttf",
    url: "https://raw.githubusercontent.com/naver/d2-coding-font/b0dc372e28d7abdba7f3cba854855ceffbd490a8/fonts/ttf/D2Coding-Bold.ttf",
    sha256: "14a0cfa4d96fbd976bc4b1a6ef81e51df353a1689d5273ebcd908c857a4f2752",
    bytes: 4_343_276,
};

/// The dots of the ship and the globe, which D2Coding does not have.
pub static CASCADIA: Font = Font {
    name: "Cascadia Mono",
    version: "2407.24",
    file: File {
        name: "CascadiaMono-VF.ttf",
        url: "https://raw.githubusercontent.com/google/fonts/722c08fc1c33743cf176c9a15ab78f1fd5c23d76/ofl/cascadiamono/CascadiaMono%5Bwght%5D.ttf",
        sha256: "78864a1b4d03767a44731454a6f24c6b7d6e93fb5f62932860eb02e409cd50cb",
        bytes: 704_344,
    },
    licence: File {
        name: "CascadiaMono-OFL.txt",
        url: "https://raw.githubusercontent.com/google/fonts/722c08fc1c33743cf176c9a15ab78f1fd5c23d76/ofl/cascadiamono/OFL.txt",
        sha256: "82c05d6c53dfa0c9025985c19e371810020b74ed2c61d51d370f2a8ab2506d52",
        bytes: 4395,
    },
    page: "https://github.com/microsoft/cascadia-code/releases",
};

/// The signs Theseus shows, all in D2Coding. A new one goes in here once
/// `the_pinned_fonts_have_what_they_are_for` says that D2Coding has it.
const SIGNS: &str = "·×±–—“”•…›←↑→↓↪↳⋯■▶▸▾◀◆◇○●☀☐☑☾⚑✓✕✗⟨⟩";
/// Lines and blocks, in D2Coding too. Many terminals draw these themselves.
const LINES: &str = "─━│┃┄┆┌┐└┘┏┓┗┛┢┼╭╯╱╲▀▄█▉▊▋▌▍▎▏░▒▓";
/// Braille, in Cascadia Mono: the first and last pattern and one between stand for all of them.
const DOTS: &str = "⠁⠿⣿";
/// The first and last syllable, one that small Korean fonts leave out, and a letter by itself.
const KOREAN: &str = "가뷁힣ㅋ";

/// The commands, as they are typed where they are talked about.
const TYPED: How = How {
    install: "theseus fonts install",
    set: "theseus fonts set",
    undo: "theseus fonts undo",
};

#[derive(Subcommand)]
pub enum Command {
    /// Install the missing ones into your own font folder. When none is missing, nothing changes.
    Install,
    /// Show the change that brings Korean letters closer together in this terminal. With `--yes`,
    /// make it.
    Set {
        /// Make the change that `theseus fonts set` shows.
        #[arg(long)]
        yes: bool,
    },
    /// Take back what `theseus fonts set` changed.
    Undo,
}

/// `theseus fonts` and what goes with it. What it does, it says in one line.
pub fn run(command: Option<&Command>) -> Result<(), String> {
    let m = Machine::this();
    let failed = |what: &str, why: Why, again: &str| match why.again {
        true => format!("{what}: {why}. To try again: {again}"),
        false => format!("{what}: {why}"),
    };
    match command {
        None => show(&format!("{}\n", report(&m, &TYPED).en())),
        Some(Command::Install) => {
            let how = TYPED.install;
            match install(&m, how, &[&D2CODING, &CASCADIA]) {
                Ok(said) => say!("Fonts: {}", said.en()),
                Err(why) if why.again => {
                    return Err(failed("the fonts are not ready", why, how));
                }
                Err(why) => return Err(failed("no fonts to install here", why, how)),
            }
        }
        Some(Command::Set { yes: true }) => {
            let how = "theseus fonts set --yes";
            let said = set(&m, how).map_err(|why| failed("nothing was changed", why, how))?;
            say!("{}", said.en());
        }
        Some(Command::Set { yes: false }) => match loose(&m) {
            Ok(None) => say!("Korean letters stand as they should here. Nothing to change."),
            Ok(Some(found)) => {
                let told = found.told().en().to_owned();
                let plan = plan(&m, found).map_err(|why| format!("{told} {why}"))?;
                show(&format!(
                    "{told}\nTo mend that, I would:\n{}\nNothing is changed yet. To do it: theseus fonts set --yes\n",
                    plan.told(&m, TYPED.undo).en()
                ));
            }
            Err(why) => {
                return Err(format!("how Korean letters stand cannot be told: {why}"));
            }
        },
        Some(Command::Undo) => {
            let how = TYPED.undo;
            let said = undo(&m, how).map_err(|why| failed("not all was taken back", why, how))?;
            say!("{}", said.en());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod korean_tests;
