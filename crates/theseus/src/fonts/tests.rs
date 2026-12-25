use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::thread;

use theseus_host::ledger::plain;

use super::fetch::sha256;
use super::*;

/// Every character outside ASCII in the string and character literals of `source`, up to its
/// tests.
fn printed(source: &str) -> BTreeSet<char> {
    let source = source.split("#[cfg(test)]\nmod ").next().unwrap_or("");
    let mut out = BTreeSet::new();
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        let raw = rest
            .strip_prefix('r')
            .map(|r| (r, r.len() - r.trim_start_matches('#').len()))
            .filter(|(r, hashes)| r[*hashes..].starts_with('"'));
        let (literal, len) = if rest.starts_with("//") {
            ("", rest.find('\n').unwrap_or(rest.len()))
        } else if let Some((_, hashes)) = raw {
            let end = format!("\"{}", "#".repeat(hashes));
            let from = 2 + hashes;
            let to = from + rest[from..].find(&end).expect("a raw string ends");
            (&rest[from..to], to + end.len())
        } else if c == '"' {
            let mut escaped = false;
            let to = rest[1..]
                .find(|c| {
                    let end = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    end
                })
                .expect("a string ends");
            (&rest[1..=to], to + 2)
        } else if let Some(char) = rest.strip_prefix('\'') {
            // a lifetime has no second quote after its first letter
            let one = char.chars().next().map_or(0, char::len_utf8);
            let len = match char.as_bytes().first() {
                Some(b'\\') => 2 + char[2..].find('\'').expect("a character ends"),
                _ => one,
            };
            match char[len..].starts_with('\'') {
                true => (&char[..len], len + 2),
                false => ("", 1),
            }
        } else {
            ("", c.len_utf8())
        };
        out.extend(literal.chars().filter(|c| !c.is_ascii()));
        for escape in literal.split("\\u{").skip(1) {
            let hex = escape.split('}').next().unwrap_or("");
            let c = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
            out.extend(c.filter(|c| !c.is_ascii()));
        }
        rest = &rest[len..];
    }
    out
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("tests.rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_character_theseus_prints_has_a_font() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(crates).unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    let mut seen = BTreeSet::new();
    let mut without = Vec::new();
    for file in files.iter().filter(|f| !f.ends_with("fonts/mod.rs")) {
        let source = std::fs::read_to_string(file).unwrap();
        for c in printed(&source) {
            if plain(&c.to_string()).is_empty() {
                // left out of all that is printed
                continue;
            }
            seen.insert(c);
            let dots = ('\u{2800}'..='\u{28ff}').contains(&c);
            let korean = ('가'..='힣').contains(&c) || ('ㄱ'..='ㅣ').contains(&c);
            // a question mark and a colon people type, which are never drawn, and a blank that does not break
            let bare = matches!(c, '？' | '：' | '\u{a0}');
            let known = SIGNS.contains(c) || LINES.contains(c) || dots || korean || bare;
            if !known {
                without.push(format!(
                    "{c} (U+{:04X}) in {}",
                    u32::from(c),
                    file.display()
                ));
            }
        }
    }
    assert!(
        without.is_empty(),
        "in no font Theseus installs: {without:#?}\nUse one of {SIGNS}, or see whether D2Coding has it"
    );
    for c in SIGNS.chars().chain(LINES.chars()) {
        assert!(seen.contains(&c), "nothing prints {c} any more");
    }
}

#[test]
fn the_scan_reads_literals_and_nothing_else() {
    let source = "// ☃\nfn f<'a>(x: &'a str) { g(\"\\\"☾\", '⚑', '\\'', r#\"\"✓\"#, \"\\u{2717}\", 'x'); }\n/// ☂\n#[cfg(test)]\nmod tests { \"☁\" }";
    assert_eq!(printed(source), "☾⚑✓✗".chars().collect());
}

/// A computer of one's own in a scratch folder. Its `fc-list` tells of a plain Latin font, of
/// `more`, and of what lies in the person's font folder.
struct Scratch {
    dir: tempfile::TempDir,
    machine: Machine,
}

const LATIN: &str = "100\tFalse\tPlain Mono\t20-7e a0-ff 2013-2026";
const ALL: &str =
    "90\tFalse\tD2Coding\t20-7e a0-ff 2013-2026 203a 2190-22ff 2500-27ff 3131-318e ac00-d7a3";
const BRAILLE: &str = "90\tFalse\tCascadia Mono\t20-7e 2500-259f 2800-28ff";

fn scratch(more: &[&str]) -> Scratch {
    let dir = tempfile::tempdir().unwrap();
    let at = |p: &str| dir.path().join(p);
    for d in ["bin", "home", "root"] {
        std::fs::create_dir(at(d)).unwrap();
    }
    std::fs::write(at("list"), [&[LATIN], more].concat().join("\n") + "\n").unwrap();
    let fonts = at("home/.local/share/fonts/theseus");
    let script = format!(
        "#!/bin/sh\nwhile IFS= read -r l; do printf '%s\\n' \"$l\"; done < '{}'\n[ -f '{f}/D2Coding-Regular.ttf' ] && printf '%s\\n' '{ALL}'\n[ -f '{f}/CascadiaMono-VF.ttf' ] && printf '%s\\n' '{BRAILLE}'\nexit 0\n",
        at("list").display(),
        f = fonts.display(),
    );
    std::fs::write(at("bin/fc-list"), script).unwrap();
    std::fs::set_permissions(at("bin/fc-list"), PermissionsExt::from_mode(0o755)).unwrap();
    let env = [
        ("PATH", at("bin")),
        ("HOME", at("home")),
        ("TERM", "xterm-256color".into()),
    ];
    let env: BTreeMap<_, _> = env
        .into_iter()
        .map(|(k, v)| (k.into(), v.into_os_string()))
        .collect();
    let machine = Machine {
        env,
        mac: false,
        root: at("root"),
    };
    Scratch { dir, machine }
}

impl Scratch {
    fn with(mut self, name: &str, value: &str) -> Scratch {
        self.machine.env.insert(name.into(), value.into());
        self
    }

    fn lack(&self) -> Lack {
        look(&self.machine).unwrap()
    }

    /// Every file under the home folder, and what is in it.
    fn home(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                match e.path() {
                    p if p.is_dir() => walk(&p, out),
                    p => drop(out.insert(p.clone(), std::fs::read(p).unwrap())),
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.dir.path().join("home"), &mut out);
        out
    }
}

/// The two fonts as `served` has them: every file holds its own path. `spoiled` arrives as
/// something else of the same length.
fn published(spoiled: Option<&'static str>) -> [&'static Font; 2] {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = server.local_addr().unwrap();
    thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let mut asked = [0; 1024];
            let n = stream.read(&mut asked).unwrap_or(0);
            let asked = String::from_utf8_lossy(&asked[..n]).into_owned();
            let path = asked.split(' ').nth(1).unwrap_or("").to_owned();
            let agent = asked
                .to_lowercase()
                .contains("user-agent: font-installer\r");
            assert!(agent, "{asked}");
            let body = match spoiled {
                Some(name) if path.ends_with(name) => "?".repeat(path.len()),
                _ => path,
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all((head + &body).as_bytes());
        }
    });
    let leak = |s: String| -> &'static str { s.leak() };
    let file = |f: &File| {
        let path = format!("/{}", f.name);
        File {
            name: f.name,
            url: leak(format!("http://{at}{path}")),
            sha256: leak(sha256(path.as_bytes())),
            bytes: path.len(),
        }
    };
    [&D2CODING, &CASCADIA].map(|f| {
        &*Box::leak(Box::new(Font {
            file: file(&f.file),
            licence: file(&f.licence),
            ..*f
        }))
    })
}

#[test]
fn what_is_missing_arrives_once_and_a_second_run_changes_nothing() {
    let s = scratch(&[]);
    let lack = s.lack();
    assert!(lack.korean && lack.lines && lack.dots, "{lack:?}");
    assert!(lack.signs.contains('☾') && !lack.signs.contains('·'));
    assert_eq!(s.home(), BTreeMap::new(), "looking writes nothing");

    let fonts = published(None);
    let said = install(&s.machine, "a test", &fonts).unwrap();
    assert_eq!(
        said,
        "added D2Coding and Cascadia Mono. Quit your terminal and start it again to see them."
    );
    let after = s.home();
    let names: Vec<String> = after
        .keys()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            "CascadiaMono-OFL.txt",
            "CascadiaMono-VF.ttf",
            "D2Coding-OFL.txt",
            "D2Coding-Regular.ttf",
            "fonts.jsonl"
        ]
    );
    let record = String::from_utf8(after.values().last().unwrap().clone()).unwrap();
    assert!(record.contains("\"by\":\"a test\""), "{record}");
    assert!(record.contains(fonts[0].file.sha256), "{record}");

    let said = install(&s.machine, "a test", &fonts).unwrap();
    assert_eq!(said, "every character Theseus shows has one here already.");
    assert_eq!(s.home(), after);
    let told = report(&s.machine, &TYPED);
    assert!(told.starts_with("Every character"), "{told}");
    assert!(told.contains("by a test"), "{told}");
}

#[test]
fn only_what_the_system_does_not_cover_is_fetched() {
    let s = scratch(&[ALL]);
    assert_eq!(
        s.lack().fonts().iter().map(|f| f.name).collect::<Vec<_>>(),
        ["Cascadia Mono"]
    );
    install(&s.machine, "a test", &published(None)).unwrap();
    assert!(!s.home().keys().any(|p| p.ends_with("D2Coding-Regular.ttf")));

    // foot, kitty and others draw the dots themselves; a tall emoji is no sign, nor is a sign in
    // a font whose letters differ in width
    assert!(scratch(&[ALL]).with("TERM", "foot").lack().nothing());
    let emoji = "100\tTrue\tEmoji\t2600-27ff";
    let uneven = "\tFalse\tNoto Sans Symbols\t2600-27ff";
    let wide = "\tFalse\tNoto Sans Mono CJK KR\t2190-27ff 3131-318e ac00-d7a3";
    let lack = scratch(&[emoji, uneven, wide]).lack();
    assert!(lack.signs.contains('☾') && !lack.korean, "{lack:?}");
}

#[test]
fn a_file_that_is_not_the_pinned_one_is_thrown_away_and_nothing_is_written() {
    for spoiled in ["D2Coding-Regular.ttf", "CascadiaMono-OFL.txt"] {
        let s = scratch(&[]);
        let why = install(&s.machine, "a test", &published(Some(spoiled))).unwrap_err();
        assert!(why.text.contains("not the font it should be"), "{why}");
        assert!(why.again);
        assert_eq!(s.home(), BTreeMap::new());
    }
}

#[test]
fn without_a_network_a_folder_or_fontconfig_it_says_so() {
    let gone = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut fonts = published(None).map(|f| *f);
    fonts[0].licence.url = format!("http://{gone}/x").leak();
    let s = scratch(&[]);
    let why = install(&s.machine, "a test", &[&fonts[0], &fonts[1]]).unwrap_err();
    assert_eq!(why.text, "127.0.0.1 could not be reached");
    assert_eq!(s.home(), BTreeMap::new());

    let s = scratch(&[]);
    let share = s.dir.path().join("home/.local/share");
    std::fs::create_dir_all(&share).unwrap();
    let mode = |m| std::fs::set_permissions(&share, PermissionsExt::from_mode(m)).unwrap();
    mode(0o555);
    // root writes anywhere
    if std::fs::create_dir(share.join("x")).is_err() {
        let why = install(&s.machine, "a test", &published(None)).unwrap_err();
        assert_eq!(
            why.text,
            "~/.local/share/fonts/theseus cannot be written to"
        );
        assert_eq!(s.home(), BTreeMap::new());
    }
    mode(0o755);

    let s = scratch(&[]);
    std::fs::remove_file(s.dir.path().join("bin/fc-list")).unwrap();
    let why = install(&s.machine, "a test", &published(None)).unwrap_err();
    assert!(why.text.contains("fontconfig"), "{why}");
}

#[test]
fn a_font_folder_nobody_looks_in_is_not_called_a_success() {
    let s = scratch(&[]);
    let script = s.dir.path().join("bin/fc-list");
    std::fs::write(&script, format!("#!/bin/sh\nprintf '%s\\n' '{LATIN}'\n")).unwrap();
    let why = install(&s.machine, "a test", &published(None)).unwrap_err();
    assert!(why.text.contains("does not look for fonts there"), "{why}");
}

#[test]
fn where_another_computer_draws_the_letters_nothing_is_installed() {
    let ssh = ("SSH_CONNECTION", "10.0.0.2 5 10.0.0.3 22");
    for ((name, value), place, says) in [
        (ssh, Place::Ssh, "your own computer"),
        (("WSL_DISTRO_NAME", "Ubuntu"), Place::Wsl, "Windows"),
        (
            ("container", "podman"),
            Place::Container,
            "the computer around it",
        ),
        (("TERM", "linux"), Place::Console, "text console"),
        (("SUDO_USER", "me"), Place::Sudo, "without sudo"),
    ] {
        let s = scratch(&[]).with(name, value);
        assert_eq!(s.machine.place(), place);
        let why = install(&s.machine, "a test", &published(None)).unwrap_err();
        assert!(why.text.contains(says) && !why.again, "{why}");
        assert!(look(&s.machine).is_err());
        assert_eq!(s.home(), BTreeMap::new());
    }
    let s = scratch(&[]);
    let kernel = s.machine.root.join("proc/sys/kernel");
    std::fs::create_dir_all(&kernel).unwrap();
    std::fs::write(kernel.join("osrelease"), "6.6.87-microsoft-standard-WSL2").unwrap();
    assert_eq!(s.machine.place(), Place::Wsl);
    let s = scratch(&[]);
    std::fs::write(s.machine.root.join(".dockerenv"), "").unwrap();
    assert_eq!(s.machine.place(), Place::Container);
}

#[test]
fn a_mac_keeps_the_font_that_is_there_under_the_same_name() {
    let mut s = scratch(&[]);
    s.machine.mac = true;
    let fonts = s.dir.path().join("home/Library/Fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("D2Coding-Regular.ttf"), "theirs").unwrap();
    let said = install(&s.machine, "a test", &published(None)).unwrap();
    assert!(said.starts_with("added Cascadia Mono."), "{said}");
    let kept = std::fs::read_to_string(fonts.join("D2Coding-Regular.ttf")).unwrap();
    assert_eq!(kept, "theirs");
    let before = s.home();
    install(&s.machine, "a test", &published(None)).unwrap();
    assert_eq!(s.home(), before);
}

#[test]
fn the_terminal_is_named_and_so_is_the_line_that_sets_its_font() {
    for (name, value, terminal, line) in [
        ("TERM", "xterm-ghostty", "Ghostty", "font-family = D2Coding"),
        ("TERM", "xterm-kitty", "kitty", "font_family D2Coding"),
        (
            "TERM",
            "alacritty",
            "Alacritty",
            "normal = { family = \"D2Coding\" }",
        ),
        ("TERM", "foot-extra", "foot", "font=D2Coding:size=11"),
        (
            "TERM_PROGRAM",
            "WezTerm",
            "WezTerm",
            "wezterm.font(\"D2Coding\")",
        ),
        ("TERM_PROGRAM", "iTerm.app", "iTerm2", "Profiles > Text"),
        (
            "TERM_PROGRAM",
            "Apple_Terminal",
            "Terminal",
            "Profiles > Text",
        ),
        (
            "GNOME_TERMINAL_SCREEN",
            "/org/x",
            "GNOME Terminal",
            "Custom font",
        ),
        ("KONSOLE_VERSION", "250400", "Konsole", "Appearance"),
        ("WT_SESSION", "a", "Windows Terminal", "Font face"),
    ] {
        let s = scratch(&[]).with(name, value);
        let t = s.machine.terminal().unwrap();
        assert_eq!(t.name, terminal);
        assert!(t.choose.contains(line), "{}", t.choose);
        let said = install(&s.machine, "a test", &published(None)).unwrap();
        assert!(
            said.contains(&format!("Quit {terminal} and start it again")),
            "{said}"
        );
        let told = report(&s.machine, &TYPED);
        assert!(told.contains(t.choose), "{told}");
    }
    assert!(scratch(&[]).machine.terminal().is_none());
}

/// Fetches the real files: `cargo test -p theseus pinned -- --ignored`, with fontconfig here.
#[test]
#[ignore = "downloads 5 MB"]
fn the_pinned_fonts_have_what_they_are_for() {
    let dir = tempfile::tempdir().unwrap();
    for (font, chars) in [
        (&D2CODING, format!("{SIGNS}{LINES}{KOREAN}")),
        (&CASCADIA, ('\u{2800}'..='\u{28ff}').collect()),
    ] {
        let bytes = fetch::fetch(&[&font.licence, &font.file]).unwrap();
        let licence = String::from_utf8(bytes[0].clone()).unwrap();
        assert!(licence.contains("SIL Open Font License, Version 1.1"));
        let path = dir.path().join(font.file.name);
        std::fs::write(&path, &bytes[1]).unwrap();
        let out = std::process::Command::new("fc-query")
            .args(["--format", "%{spacing}\t%{color}\t%{family}\t%{charset}\n"])
            .arg(&path)
            .output()
            .unwrap();
        let told = String::from_utf8(out.stdout).unwrap();
        let it = look::Installed::read(told.lines().next().unwrap()).unwrap();
        assert!(it.even, "{}", font.name);
        for c in chars.chars() {
            assert!(it.has(c), "{} has no {c}", font.name);
        }
    }
}

/// The font that is made from the real files, as fontconfig reads it.
#[test]
#[ignore = "downloads 9 MB"]
fn the_pinned_fonts_can_be_made_over() {
    let bytes = fetch::fetch(&[&D2CODING.file, &D2CODING_BOLD]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cell = sfnt::Cell {
        width: 0.55,
        up: 0.804,
        down: 0.221,
    };
    for (old, style) in bytes.iter().zip(["Regular", "Bold"]) {
        let new = sfnt::made_over(old, &sfnt::Fit::into(cell), "Theseus Korean for X").unwrap();
        let read = |c| sfnt::Sfnt::open(&new, 0).unwrap().advance(c);
        assert_eq!((read('한'), read('⚑')), (Some(1.1), Some(0.55)));
        let path = dir.path().join(style);
        std::fs::write(&path, &new).unwrap();
        let out = std::process::Command::new("fc-query")
            .args(["--format", "%{family}|%{style}|%{spacing}\n"])
            .arg(&path)
            .output()
            .unwrap();
        let told = String::from_utf8(out.stdout).unwrap();
        assert_eq!(told, format!("Theseus Korean for X|{style}|90\n"));
    }
}

/// With the real fontconfig, where there is one.
#[test]
fn looking_before_anyone_asked_leaves_nothing_behind() {
    let mut s = scratch(&[]);
    let path = std::env::var_os("PATH").unwrap();
    s.machine.env.insert("PATH".into(), path);
    if s.machine.ask("fc-list", &["--version"]).is_none() {
        return;
    }
    let dir = s.dir.path().to_owned();
    let tmp = dir.join("tmp");
    std::fs::create_dir(&tmp).unwrap();
    let conf = "<fontconfig><dir prefix=\"xdg\">fonts</dir><cachedir prefix=\"xdg\">fontconfig</cachedir></fontconfig>";
    std::fs::write(dir.join("its.conf"), conf).unwrap();
    let share = dir.join("home/.local/share/fonts");
    std::fs::create_dir_all(&share).unwrap();
    let s = s
        .with("TMPDIR", tmp.to_str().unwrap())
        .with("XDG_DATA_DIRS", dir.join("none").to_str().unwrap())
        .with("FONTCONFIG_FILE", dir.join("its.conf").to_str().unwrap());
    let lack = peek(&s.machine).unwrap();
    assert!(
        lack.korean && lack.dots,
        "its own settings are read: {lack:?}"
    );
    assert_eq!(s.home(), BTreeMap::new());
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0);
    // the test would not notice a cache it never makes
    look(&s.machine).unwrap();
    assert_ne!(s.home(), BTreeMap::new());
}
