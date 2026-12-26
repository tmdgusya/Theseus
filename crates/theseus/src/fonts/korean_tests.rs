//! Korean letters: whether they stand too far apart, and what is done about it. The fonts are
//! made up here, and `fc-match` answers as it would where there are two of them and Noto.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::config::{Kind, choice};
use super::fetch::sha256;
use super::mend::{Source, set_from};
use super::sfnt::{Cell, Fit, Sfnt, file, made_over};
use super::*;

/// A font of four glyphs in units of 1/1000: an empty one, a box for `M` and `i`, one with a
/// curve and a hole for 한, and the two put together.
fn font(latin: u16, korean: Option<u16>, up: i16, down: i16) -> Vec<u8> {
    let be = |all: &[i32]| -> Vec<u8> {
        let two = |n: &i32| (*n as u16).to_be_bytes();
        all.iter().flat_map(two).collect()
    };
    let mut boxed = be(&[1, 50, 0, 450, 700, 3, 0]);
    // on the curve; x: +50 +400 0 -400, y: 0 0 +700 0
    boxed.extend([1 | 2 | 16 | 32, 1 | 32, 1 | 16, 1 | 32]);
    boxed.extend([50]);
    boxed.extend(be(&[400, -400, 700]));
    let mut han = be(&[2, 100, -150, 900, 790, 3, 7, 2]);
    // two bytes of instructions, then eight points off and on the curve, the last six alike
    han.extend([0xb0, 0x00, 0x01, 0x00, 0x01 | 8, 5]);
    han.extend(be(&[100, 800, 0, -800, 200, 100, 0, -100]));
    han.extend(be(&[-150, 0, 940, 0, -500, 0, 100, 0]));
    // glyph 1 as it is, glyph 2 moved by bytes
    let mut both = be(&[-1, 50, -160, 910, 780, 0x23, 1, 0, 0, 0x02, 2]);
    both.extend([10, 0xf6]);
    let (mut glyf, mut loca) = (Vec::new(), vec![0, 0]);
    for shape in [boxed, han, both] {
        glyf.extend(shape);
        glyf.resize(glyf.len().next_multiple_of(2), 0);
        loca.push(glyf.len() as i32 / 2);
    }
    let mut head = vec![0; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    let mut hhea = vec![0; 36];
    hhea[4..8].copy_from_slice(&be(&[up.into(), (-down).into()]));
    hhea[34..36].copy_from_slice(&3u16.to_be_bytes());
    let mut maxp = vec![0; 32];
    maxp[4..6].copy_from_slice(&4u16.to_be_bytes());
    let wide = korean.unwrap_or(0).into();
    let hmtx = be(&[latin.into(), 0, latin.into(), 50, wide, 100, 50]);
    let han = if korean.is_some() { 0xd55c } else { 0xe000 };
    let segments = be(&[
        4,
        48,
        0,
        8,
        0,
        0,
        0,
        0x4d,
        0x69,
        han,
        0xffff,
        0,
        0x4d,
        0x69,
        han,
        0xffff,
        1 - 0x4d,
        1 - 0x69,
        2 - han,
        1,
        0,
        0,
        0,
        0,
    ]);
    let cmap = [be(&[0, 1, 3, 1, 0, 12]), segments].concat();
    let names = [
        (0, "Someone made it"),
        (1, "Made Up"),
        (2, "Regular"),
        (5, "Version 3"),
        (13, "Under a licence"),
        (14, "https://example.com"),
    ];
    let (mut rows, mut texts) = (be(&[0, names.len() as i32, 78]), Vec::new());
    for (id, text) in names {
        let len = 2 * text.len() as i32;
        rows.extend(be(&[3, 1, 0x409, id, len, texts.len() as i32]));
        texts.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    }
    file(vec![
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"maxp", maxp),
        (*b"hmtx", hmtx),
        (*b"cmap", cmap),
        (*b"loca", be(&loca)),
        (*b"glyf", glyf),
        (*b"OS/2", vec![0; 78]),
        (*b"name", [rows, texts].concat()),
    ])
    .unwrap()
}

/// Left, bottom, right and top of each glyph as its header tells them.
fn edges(font: &[u8]) -> Vec<[i16; 4]> {
    let from = |tag: &[u8; 4]| {
        let row = (0..20).map(|n| 12 + 16 * n);
        let row = row.into_iter().find(|r| font[*r..r + 4] == *tag).unwrap();
        let at = font[row + 8..row + 12].try_into().unwrap();
        u32::from_be_bytes(at) as usize
    };
    let (loca, glyf) = (from(b"loca"), from(b"glyf"));
    let long = font[from(b"head") + 51] == 1;
    let place = |n: usize| match long {
        true => u32::from_be_bytes(font[loca + 4 * n..loca + 4 * n + 4].try_into().unwrap()),
        false => {
            2 * u32::from(u16::from_be_bytes(
                font[loca + 2 * n..loca + 2 * n + 2].try_into().unwrap(),
            ))
        }
    };
    let edge = |n: usize, k: usize| {
        let at = glyf + place(n) as usize + 2 + 2 * k;
        i16::from_be_bytes([font[at], font[at + 1]])
    };
    (1..4).map(|n| [0, 1, 2, 3].map(|k| edge(n, k))).collect()
}

#[test]
fn a_font_is_made_over_to_the_letter_and_keeps_its_makers() {
    let old = font(500, Some(1000), 850, 230);
    let same = Fit {
        wide: 1.0,
        high: 1.0,
        lift: 0.0,
    };
    // what it reads is what is there: the edges are worked out from the points
    let as_is = made_over(&old, &same, "Copy").unwrap();
    assert_eq!(edges(&as_is), edges(&old));
    let fit = Fit {
        wide: 1.2,
        high: 1.1,
        lift: -0.05,
    };
    let new = made_over(&old, &fit, "Theseus Korean for X").unwrap();
    assert_eq!(edges(&new)[0], [60, -50, 540, 720]);
    assert_eq!(edges(&new)[1], [120, -215, 1080, 819]);
    let read = Sfnt::open(&new, 0).unwrap();
    assert_eq!(read.advance('한'), Some(1.2));
    assert_eq!(read.advance('M'), Some(0.6));
    assert_eq!(read.advance('글'), None);
    let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_be_bytes).collect() };
    let has = |s: &str| new.windows(2 * s.len()).any(|w| w == utf16(s));
    for kept in ["Theseus Korean for X", "Someone made it", "Under a licence"] {
        assert!(has(kept), "{kept}");
    }
    // the whole file adds up to what the format asks for
    let sum = new.chunks(4).fold(0u32, |sum, c| {
        sum.wrapping_add(u32::from_be_bytes(c.try_into().unwrap()))
    });
    assert_eq!(sum, 0xB1B0_AFBA);
}

#[test]
fn a_broken_font_is_refused_and_nothing_else_happens() {
    let whole = font(550, Some(1000), 850, 230);
    let fit = Fit::into(Sfnt::open(&whole, 0).unwrap().cell().unwrap());
    // the last bytes only fill the file up
    for len in 0..whole.len() - 3 {
        let cut = &whole[..len];
        assert!(made_over(cut, &fit, "X").is_none(), "{len}");
    }
    for at in 0..whole.len() {
        for by in [0x01, 0x80, 0xff] {
            let mut odd = whole.clone();
            odd[at] ^= by;
            let _ = made_over(&odd, &fit, "X");
            if let Some(font) = Sfnt::open(&odd, 0) {
                let _ = (font.cell(), font.advance('한'));
            }
        }
    }
}

#[test]
fn letters_grow_no_higher_than_the_line_and_never_leave_it() {
    for (width, up, down) in [
        (0.55, 0.804, 0.221),
        (0.6, 1.02, 0.3),
        (0.602, 0.928, 0.236),
        (0.6, 0.833, 0.3),
        (0.6, 0.7, 0.2),
    ] {
        let fit = Fit::into(Cell { width, up, down });
        assert_eq!(fit.wide, 2.0 * width);
        let (top, bottom) = (fit.high * 0.80 + fit.lift, fit.high * 0.155 - fit.lift);
        assert!(top <= up + 1e-9 && bottom <= down + 1e-9, "{fit:?}");
        assert!(fit.high <= fit.wide && fit.lift <= 0.0);
    }
}

pub(crate) struct Desk {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) machine: Machine,
}

/// A computer with two fonts, one as wide as most and one half as wide as it is high, and Noto
/// for Korean. `fc-match` heeds a rule of Theseus's as the real one does.
pub(crate) fn desk(term: &str) -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let at = |p: &str| dir.path().join(p);
    for d in ["bin", "home/.config", "fonts", "root"] {
        std::fs::create_dir_all(at(d)).unwrap();
    }
    std::fs::write(at("fonts/wide.ttf"), font(600, None, 1020, 300)).unwrap();
    std::fs::write(at("fonts/half.ttf"), font(500, None, 850, 230)).unwrap();
    std::fs::write(at("fonts/noto.ttf"), font(610, Some(920), 1160, 288)).unwrap();
    let script = format!(
        r#"#!/bin/sh
for asked; do :; done
line() {{ printf '%s\t%s\t0\t%s\n' "$1" "$2" "$3"; }}
wide() {{ line 'Wide Mono' '{d}/fonts/wide.ttf' 20-7e; }}
noto() {{ line 'Noto Sans CJK' '{d}/fonts/noto.ttf' '20-7e ac00-d7a3'; }}
made='{d}/home/.local/share/fonts/theseus/TheseusKorean-WideMono-Regular.ttf'
ours() {{ line 'Theseus Korean for Wide' "$made" '20-7e ac00-d7a3'; }}
rules='{d}/home/.config/fontconfig/conf.d/99-theseus-korean-'
[ -e '{d}/deaf' ] && rules=/nowhere
ruled() {{ [ -f "$rules${{asked##*prgname=}}.conf" ] && [ -f "$made" ]; }}
case "$asked" in
  # the best one that has the letter, and all in order
  *:charset=*:prgname=*) if ruled; then ours; else noto; fi;;
  *:prgname=*) wide; ruled && ours; noto;;
  'Half Mono') line 'Half Mono' '{d}/fonts/half.ttf' 20-7e;;
  'Theseus Korean for Wide') if [ -f "$made" ]; then ours; else wide; fi;;
  *charset*|'Noto Sans CJK') noto;;
  *) wide;;
esac
"#,
        d = dir.path().display()
    );
    let list = "#!/bin/sh\necho '100\tFalse\tPlain Mono\t20-ffff'\n";
    for (name, text) in [("fc-match", script.as_str()), ("fc-list", list)] {
        let file = at("bin").join(name);
        std::fs::write(&file, text).unwrap();
        std::fs::set_permissions(&file, PermissionsExt::from_mode(0o755)).unwrap();
    }
    let env = [
        ("PATH", at("bin")),
        ("HOME", at("home")),
        ("TERM", term.into()),
    ];
    let machine = Machine {
        env: env
            .into_iter()
            .map(|(k, v)| (k.into(), v.into_os_string()))
            .collect(),
        mac: false,
        root: at("root"),
    };
    Desk { dir, machine }
}

impl Desk {
    fn config(&self, rel: &str) -> PathBuf {
        self.dir.path().join("home/.config").join(rel)
    }

    pub(crate) fn write(&self, rel: &str, text: &str) {
        let file = self.config(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    /// Every file under the home folder but the record and the copies.
    fn home(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                match e.path() {
                    p if p.ends_with(".local/share/theseus") => {}
                    p if p.is_dir() => walk(&p, out),
                    p => drop(out.insert(p.clone(), std::fs::read(p).unwrap())),
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.dir.path().join("home"), &mut out);
        out
    }

    /// The files the font is made from, in the font folder already, so that nothing is fetched.
    pub(crate) fn source(&self) -> Source {
        let folder = self.machine.folder().unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let made = |name: &'static str, bytes: Vec<u8>| {
            std::fs::write(folder.join(name), &bytes).unwrap();
            File {
                name,
                url: "http://127.0.0.1:1/x",
                sha256: sha256(&bytes).leak(),
                bytes: bytes.len(),
            }
        };
        Source {
            regular: made("D2Coding-Regular.ttf", font(500, Some(1000), 850, 230)),
            bold: made("D2Coding-Bold.ttf", font(500, Some(1000), 850, 230)),
            licence: made("D2Coding-OFL.txt", b"free".to_vec()),
        }
    }
}

const FOOT: &str = "foot/foot.ini";
const GHOSTTY: &str = "ghostty/config";

#[test]
fn it_is_loose_only_where_two_columns_are_wider_than_the_letter() {
    let d = desk("foot");
    d.write(FOOT, "[main]\nfont=Wide Mono:size=13\n");
    let found = loose(&d.machine).unwrap().unwrap();
    assert_eq!(
        found.told().en(),
        "Korean letters stand too far apart in foot: each gets two columns, and a letter of Noto Sans CJK fills only 77% of two columns of Wide Mono."
    );
    d.write(FOOT, "font=Half Mono:size=13\n");
    assert_eq!(loose(&d.machine).unwrap(), None);
    // another font to fall back on is no cure, unless it is set larger
    d.write(FOOT, "font=Wide Mono:size=10,Noto Sans CJK:size=10\n");
    let found = loose(&d.machine).unwrap().unwrap();
    let why = plan(&d.machine, found).unwrap_err();
    assert!(
        why.text.en().contains("take that out of its settings"),
        "{why}"
    );
    d.write(FOOT, "font=Wide Mono:size=10,Noto Sans CJK:size=13\n");
    assert_eq!(loose(&d.machine).unwrap(), None);

    let why = |term| loose(&desk(term).machine).unwrap_err().text;
    assert!(
        why("wezterm")
            .en()
            .contains("I cannot read the settings of WezTerm")
    );
    assert!(
        why("xterm-ghostty")
            .en()
            .contains("name one in its settings")
    );
    assert!(
        why("xterm-256color")
            .en()
            .contains("does not say which one it is")
    );
    let mut far = desk("foot");
    let ssh = ("SSH_CONNECTION".into(), "1 2 3 4".into());
    far.machine.env.extend([ssh]);
    assert!(
        loose(&far.machine)
            .unwrap_err()
            .text
            .en()
            .contains("over SSH")
    );
}

#[test]
fn the_settings_of_a_terminal_are_read_as_it_reads_them() {
    let main = |d: &Desk, kind| choice(&d.machine, kind).unwrap().main;
    let d = desk("foot");
    for kind in [Kind::Foot, Kind::Kitty, Kind::Alacritty] {
        assert_eq!(main(&d, kind).as_deref(), Some("monospace"), "{kind:?}");
    }
    assert_eq!(main(&d, Kind::Ghostty), None);

    let home = d.dir.path().join("home");
    d.write("shared.ini", "font=Shared Mono\n[colors]\nfont=No\n");
    d.write(
        FOOT,
        "#font=No\nfont=First\ninclude=~/.config/shared.ini\n[bell]\nfont=No\n",
    );
    assert_eq!(main(&d, Kind::Foot).as_deref(), Some("Shared Mono"));

    d.write(
        "kitty/kitty.conf",
        "include theme.conf\nfont_family  Dank Mono\n",
    );
    d.write(
        "kitty/theme.conf",
        "font_family No\nsymbol_map U+E000-U+F8FF Icons\nsymbol_map U+3131,U+AC00-U+D7A3 D2Coding\ninclude kitty.conf\n",
    );
    let kitty = choice(&d.machine, Kind::Kitty).unwrap();
    assert_eq!(kitty.main.as_deref(), Some("Dank Mono"));
    assert_eq!(kitty.more, [("D2Coding".to_owned(), 1.0)]);
    d.write(
        "kitty/kitty.conf",
        "font_family style=Bold family=\"Dank Mono\" x=1\n",
    );
    assert_eq!(main(&d, Kind::Kitty).as_deref(), Some("Dank Mono"));
    d.write("kitty/kitty.conf", "globinclude *.conf\n");
    let why = choice(&d.machine, Kind::Kitty).unwrap_err();
    assert_eq!(why.en(), "~/.config/kitty/kitty.conf uses globinclude");

    d.write(
        "alacritty/alacritty.toml",
        "general.import = [\"~/a.toml\", \"b.toml\"]\n[font]\nsize = 3\n",
    );
    std::fs::write(home.join("a.toml"), "font.normal.family = \"A\"").unwrap();
    d.write("alacritty/b.toml", "[font.normal]\nfamily = \"B\"\n");
    assert_eq!(main(&d, Kind::Alacritty).as_deref(), Some("B"));

    d.write(
        GHOSTTY,
        "font-family = No\nfont-family = \"\"\nfont-family = \"Dank Mono\"\nconfig-file = ?\"gone\"\n",
    );
    let ghostty = choice(&d.machine, Kind::Ghostty).unwrap();
    assert_eq!(ghostty.main.as_deref(), Some("Dank Mono"));
    assert_eq!(ghostty.last, Some(d.config(GHOSTTY)));
    // what it includes is read last, so a line at the end of this file would come before it
    d.write(GHOSTTY, "config-file = fonts\nfont-size = 3\n");
    d.write("ghostty/fonts", "font-family = Dank Mono\n");
    let ghostty = choice(&d.machine, Kind::Ghostty).unwrap();
    assert_eq!(ghostty.main.as_deref(), Some("Dank Mono"));
    assert_eq!(ghostty.last, None);
}

#[test]
fn it_is_set_as_shown_and_taken_back_to_the_letter() {
    for (term, rel, text, program) in [
        ("foot", FOOT, "font=Wide Mono", "foot"),
        (
            "xterm-kitty",
            "kitty/kitty.conf",
            "font_family Wide Mono",
            "kitty",
        ),
        (
            "alacritty",
            "alacritty/alacritty.toml",
            "font.normal.family = \"Wide Mono\"",
            "alacritty",
        ),
    ] {
        let d = desk(term);
        d.write(rel, text);
        let source = d.source();
        let before = d.home();
        let shown = plan(&d.machine, loose(&d.machine).unwrap().unwrap()).unwrap();
        let shown = shown.told(&d.machine, "x undo");
        assert_eq!(d.home(), before, "showing changes nothing");

        let said = set_from(&d.machine, "a test", &source).unwrap();
        assert!(said.en().starts_with("Korean is set for "), "{said:?}");
        assert_eq!(loose(&d.machine).unwrap(), None);
        let rule = d.config(&format!(
            "fontconfig/conf.d/99-theseus-korean-{program}.conf"
        ));
        let rule = std::fs::read_to_string(rule).unwrap();
        for line in rule.lines() {
            assert!(shown.en().contains(line), "{line} was not shown: {shown:?}");
        }
        assert!(rule.contains(&format!("<string>{program}</string>")));
        let added = d.home().len() - before.len();
        assert_eq!(added, 3, "two fonts and the rule");
        assert_eq!(std::fs::read_to_string(d.config(rel)).unwrap(), text);

        let after = d.home();
        let again = set_from(&d.machine, "a test", &source).unwrap();
        assert_eq!(again.en(), "Korean letters stand as they should here.");
        assert_eq!(d.home(), after);

        undo(&d.machine, "a test").unwrap();
        assert_eq!(d.home(), before);
        let nothing = undo(&d.machine, "a test").unwrap();
        assert!(nothing.en().contains("nothing to take back"), "{nothing:?}");
        let record = d.machine.record().unwrap();
        let record = std::fs::read_to_string(record).unwrap();
        assert_eq!(record.lines().count(), 2, "{record}");
    }
}

#[test]
fn a_file_of_the_user_gets_marked_lines_through_its_link_and_a_copy() {
    // without a newline at its end, with another program's lines, and read-only for others
    let d = desk("xterm-ghostty");
    let text = "font-family = Wide Mono\n# mine\ntheme = x";
    let real = d.dir.path().join("home/dotfiles/ghostty");
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::write(&real, text).unwrap();
    std::fs::set_permissions(&real, PermissionsExt::from_mode(0o640)).unwrap();
    std::fs::create_dir_all(d.config("ghostty")).unwrap();
    let link = d.config(GHOSTTY);
    std::os::unix::fs::symlink("../../dotfiles/ghostty", &link).unwrap();
    let source = d.source();

    let shown = plan(&d.machine, loose(&d.machine).unwrap().unwrap()).unwrap();
    let shown = shown.told(&d.machine, "x undo");
    assert!(
        shown.en().contains("~/.config/ghostty/config (that is "),
        "{shown:?}"
    );
    assert!(shown.en().contains("dotfiles/ghostty)"), "{shown:?}");
    set_from(&d.machine, "a test", &source).unwrap();
    let now = std::fs::read_to_string(&real).unwrap();
    let added = now.strip_prefix(&format!("{text}\n")).unwrap();
    assert_eq!(added.lines().count(), 3, "{now}");
    assert!(added.contains("\nfont-family = \"Theseus Korean for Wide\"\n"));
    assert!(added.lines().all(|l| shown.en().contains(l)), "{shown:?}");
    assert!(link.is_symlink());
    let mode = std::fs::metadata(&real).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
    let copies = d.machine.record().unwrap().with_file_name("copies");
    let copy = std::fs::read_dir(copies).unwrap().next().unwrap().unwrap();
    assert_eq!(std::fs::read_to_string(copy.path()).unwrap(), text);
    assert_eq!(loose(&d.machine).unwrap(), None);

    // what the user adds later stays, and only the marked lines go
    std::fs::write(&real, format!("{now}later = 1\n")).unwrap();
    undo(&d.machine, "a test").unwrap();
    let rest = std::fs::read_to_string(&real).unwrap();
    assert_eq!(rest, format!("{text}\nlater = 1\n"));
    assert!(link.is_symlink());

    // half of the marks are gone: it does not guess where its lines end
    std::fs::write(&real, now.replace("# <<< Theseus", "")).unwrap();
    let why = undo(&d.machine, "a test").unwrap_err();
    assert!(why.text.en().contains("take them out by hand"), "{why}");
}

#[test]
fn what_cannot_be_set_leaves_everything_as_it_was() {
    // nothing at hand and no network
    let d = desk("foot");
    d.write(FOOT, "font=Wide Mono");
    let mut source = d.source();
    std::fs::remove_dir_all(d.machine.folder().unwrap()).unwrap();
    let before = d.home();
    let why = set_from(&d.machine, "a test", &source).unwrap_err();
    assert_eq!(why.text.en(), "127.0.0.1 could not be reached");
    assert_eq!(d.home(), before);

    // fontconfig does not read the rule: it is not called a success
    source = d.source();
    let before = d.home();
    std::fs::write(d.dir.path().join("deaf"), "").unwrap();
    let why = set_from(&d.machine, "a test", &source).unwrap_err();
    assert!(why.text.en().contains("so I took it back"), "{why}");
    assert_eq!(d.home(), before);

    // the settings cannot be written
    let d = desk("xterm-ghostty");
    d.write(GHOSTTY, "font-family = Wide Mono\n");
    let source = d.source();
    let before = d.home();
    let mode = |m| {
        let dir = d.config("ghostty");
        std::fs::set_permissions(dir, PermissionsExt::from_mode(m)).unwrap();
    };
    mode(0o555);
    let why = set_from(&d.machine, "a test", &source);
    mode(0o755);
    // root writes anywhere
    if let Err(why) = why {
        assert!(why.text.en().contains("cannot be written to"), "{why}");
        assert_eq!(d.home(), before);
    }
}

/// With the real fontconfig, where there is one, and rules of the person's own that put their
/// font and another Korean one before all else.
#[test]
fn it_comes_before_what_the_person_put_behind_their_font() {
    let Some(real) =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).find(|dir| {
            ["fc-match", "fc-list"]
                .iter()
                .all(|p| dir.join(p).is_file())
        })
    else {
        return;
    };
    for (term, rel, text) in [
        ("foot", FOOT, "font=Wide Mono"),
        ("foot", FOOT, "font=monospace"),
        (
            "alacritty",
            "alacritty/alacritty.toml",
            "font.normal.family = \"Wide Mono\"",
        ),
        ("xterm-kitty", "kitty/kitty.conf", "font_family Wide Mono"),
        ("xterm-kitty", "kitty/kitty.conf", "# as it comes"),
        ("xterm-ghostty", GHOSTTY, "font-family = Wide Mono"),
    ] {
        let mut d = desk(term);
        d.write(rel, text);
        for (file, name) in [("wide", "Wide Mono"), ("noto", "Other Korean")] {
            let path = d.dir.path().join(format!("fonts/{file}.ttf"));
            let as_is = Fit {
                wide: 1.0,
                high: 1.0,
                lift: 0.0,
            };
            let named = made_over(&std::fs::read(&path).unwrap(), &as_is, name).unwrap();
            std::fs::write(&path, named).unwrap();
        }
        std::fs::remove_file(d.dir.path().join("fonts/half.ttf")).unwrap();
        d.write(
            "fontconfig/conf.d/60-mine.conf",
            r#"<fontconfig>
  <alias binding="strong"><family>Wide Mono</family>
    <accept><family>Other Korean</family></accept></alias>
  <alias binding="strong"><family>monospace</family>
    <prefer><family>Wide Mono</family><family>Other Korean</family></prefer></alias>
</fontconfig>"#,
        );
        // what comes with fontconfig, as far as it matters here
        let conf = d.dir.path().join("fonts.conf");
        let rules = format!(
            r#"<fontconfig><dir>{0}/fonts</dir><dir prefix="xdg">fonts</dir>
<cachedir>{0}/cache</cachedir>
<match target="pattern"><test name="family" compare="contains"><string>mono</string></test>
  <edit name="family" mode="append_last"><string>monospace</string></edit></match>
<include ignore_missing="yes" prefix="xdg">fontconfig/conf.d</include>
<match target="pattern"><test name="family"><string>monospace</string></test>
  <edit name="family" mode="prepend_first" binding="strong"><string>Wide Mono</string></edit>
</match></fontconfig>"#,
            d.dir.path().display()
        );
        std::fs::write(&conf, rules).unwrap();
        let source = d.source();
        d.machine.env.insert("PATH".into(), real.clone().into());
        d.machine.env.insert("FONTCONFIG_FILE".into(), conf.into());
        let found = loose(&d.machine).unwrap().expect("loose before");
        assert_eq!(found.korean, "Other Korean", "{term} {text}");
        let said = set_from(&d.machine, "a test", &source);
        assert!(said.is_ok(), "{term} {rel}: {said:?}");
        assert_eq!(loose(&d.machine).unwrap(), None);
        undo(&d.machine, "a test").unwrap();
        assert!(loose(&d.machine).unwrap().is_some());
    }
}

/// foot whose settings call it `xterm-256color`, as many do, and which says nothing else.
#[test]
fn a_terminal_that_goes_by_another_name_is_known_by_what_started_it() {
    let mut d = desk("xterm-256color");
    d.write(FOOT, "font=Wide Mono:size=13\n");
    let name = |d: &Desk| d.machine.terminal().map(|t| t.name);
    let runs = |pid: &str, name: &str, parent: u32| {
        let dir = d.machine.root.join("proc").join(pid);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("stat"), format!("7 ({name}) S {parent} 1 1 0")).unwrap();
    };
    runs("self", "theseus", 30);
    runs("30", "a (b) c", 20);
    runs("20", "systemd", 0);
    assert_eq!(name(&d), None);
    runs("20", "foot", 10);
    runs("10", "alacritty", 1);
    assert_eq!(name(&d), Some("foot"));
    assert!(loose(&d.machine).unwrap().is_some());
    // it was started from a shell in Alacritty and got this from there
    d.machine
        .env
        .insert("ALACRITTY_WINDOW_ID".into(), "1".into());
    assert_eq!(name(&d), Some("foot"));

    // in tmux it is who looks at it that counts, not who started it
    d.machine
        .env
        .remove(std::ffi::OsStr::new("ALACRITTY_WINDOW_ID"));
    d.machine.env.insert("TMUX".into(), "x,1,0".into());
    let tmux = d.dir.path().join("bin/tmux");
    let script = "#!/bin/sh\ncase \"$3\" in *termname*) echo xterm-256color;; *pid*) echo 50;; *) exit 1;; esac\n";
    std::fs::write(&tmux, script).unwrap();
    std::fs::set_permissions(&tmux, PermissionsExt::from_mode(0o755)).unwrap();
    assert_eq!(name(&d), None);
    let dir = d.machine.root.join("proc/50");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("stat"), "50 (tmux: client) S 10 1 1 0").unwrap();
    assert_eq!(name(&d), Some("Alacritty"));
}
