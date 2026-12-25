//! Fonts from the bridge. Nothing here reaches the network: what would be fetched is refused
//! before that.

use std::os::unix::fs::PermissionsExt;

use theseus_tui::Fonts as Line;

use super::*;
use crate::fonts::{Machine, Place};

/// A computer whose `fc-list` prints `list`.
fn machine(d: &Path, list: &str, env: &[(&str, &str)]) -> Machine {
    let fc = d.join("bin/fc-list");
    write(d, "bin/fc-list", &format!("#!/bin/sh\necho '{list}'\n"));
    std::fs::set_permissions(&fc, PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(d.join("root")).unwrap();
    std::fs::create_dir_all(d.join("home")).unwrap();
    let own = [
        ("PATH", d.join("bin").display().to_string()),
        ("HOME", d.join("home").display().to_string()),
    ];
    let env = env.iter().map(|(k, v)| (*k, (*v).to_owned()));
    Machine {
        env: own
            .into_iter()
            .chain(env)
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
        mac: false,
        root: d.join("root"),
    }
}

const NONE: &str = "100\tFalse\tPlain Mono\t20-7e";
const ALL: &str = "100\tFalse\tWhole Mono\t20-ffff";
const SSH: (&str, &str) = ("SSH_CONNECTION", "10.0.0.2 5 10.0.0.3 22");

/// `helm` once it has looked.
fn looked(helm: Helm) -> Helm {
    let deadline = Instant::now() + Duration::from_secs(30);
    while lock(&helm.fonts.as_ref().unwrap().state).lack.is_none() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    helm
}

fn news(helm: &mut Helm) -> Vec<Reply> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let news = helm.news();
        if !news.is_empty() || Instant::now() > deadline {
            return news;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_line_is_there_when_something_is_missing_and_not_after_not_now() {
    let dir = world(&[]);
    let d = dir.path();
    let fresh = || helm(d, None, Mode::Pilot);
    let with = |list, env: &[_]| looked(fresh().with_fonts(machine(d, list, env)));
    assert_eq!(with(ALL, &[]).fonts(), None);
    for quiet in [
        ("WSL_DISTRO_NAME", "Ubuntu"),
        ("container", "podman"),
        ("SUDO_USER", "me"),
    ] {
        assert_eq!(with(NONE, &[quiet]).fonts(), None, "{quiet:?}");
    }
    let mut blind = machine(d, NONE, &[]);
    blind.env.insert("PATH".into(), d.join("empty").into());
    assert_eq!(
        looked(fresh().with_fonts(blind)).fonts(),
        None,
        "no fontconfig"
    );

    let mut bridge = with(NONE, &[]);
    let Some(Line::Offer { text, yes, .. }) = bridge.fonts() else {
        panic!("{:?}", bridge.fonts());
    };
    assert_eq!(text, "Korean text and some signs have no font here yet.");
    assert_eq!(yes, "Install");
    assert!(
        !d.join("home/.local").exists(),
        "nothing is written before the pick"
    );

    assert_eq!(bridge.pick_fonts(false), Ok(String::new()));
    assert_eq!(bridge.fonts(), None);
    let note = std::fs::read_to_string(d.join("home/.local/share/theseus/fonts.jsonl")).unwrap();
    assert!(note.contains("\"did\":\"not now\""), "{note}");
    assert_eq!(with(NONE, &[]).fonts(), None, "nor in the next one");
    assert_eq!(with(NONE, &[SSH]).fonts(), None);
}

#[test]
fn over_ssh_it_says_how_and_installs_nothing() {
    let dir = world(&[]);
    let d = dir.path();
    let m = machine(d, NONE, &[SSH]);
    assert_eq!(m.place(), Place::Ssh);
    let mut bridge = looked(helm(d, None, Mode::Pilot).with_fonts(m));
    assert!(matches!(bridge.fonts(), Some(Line::Offer { yes, .. }) if yes == "Show how"));
    let refused = bridge.submit("/fonts install").unwrap_err();
    assert!(refused.contains("your own computer"), "{refused}");
    assert!(
        bridge
            .moot("/fonts install")
            .unwrap()
            .contains("your own computer")
    );
    let how = bridge.pick_fonts(true).unwrap();
    assert!(
        how.contains("naver/d2-coding-font") && how.contains("theseus fonts install"),
        "{how}"
    );
    assert_eq!(bridge.fonts(), None);
    assert!(!d.join("home/.local/share/fonts").exists());
}

#[test]
fn it_is_asked_for_in_plain_words_and_done_from_the_card() {
    let dir = world(&[("theseus", &plays("voice.json"))]);
    let d = dir.path();
    turns(
        d,
        "voice.json",
        json!([
            { "run": ["return await bridge.offer({ do: 'fonts.install' });"] }, { "text": "I can." },
        ]),
    );
    let mut bridge = looked(helm(d, None, Mode::Yolo).with_fonts(machine(d, NONE, &[])));
    bridge.submit("한글이 네모로 보여").unwrap();
    quiet(&bridge);
    let l = ledger(d);
    let offered = card(&l);
    assert_eq!(offered.options[0].line, "/fonts install");
    assert_eq!(bridge.moot("/fonts install"), None);
    assert!(
        !d.join("home/.local").exists(),
        "a card does nothing by itself"
    );

    // fontconfig is gone by the time it is picked: it says so, and how to try again
    std::fs::remove_file(d.join("bin/fc-list")).unwrap();
    bridge.choose(offered.id, Some(0)).unwrap();
    let news = news(&mut bridge);
    let [Err(why)] = news.as_slice() else {
        panic!("{news:?}");
    };
    assert!(
        why.contains("fontconfig") && why.ends_with("/fonts install tries again."),
        "{why}"
    );

    // where nothing is missing the card says that instead of offering it
    let whole = looked(helm(d, None, Mode::Pilot).with_fonts(machine(d, ALL, &[])));
    let moot = whole.moot("/fonts install").unwrap();
    assert_eq!(moot, "every character has a font here already");
}

#[test]
fn asking_what_is_missing_needs_nothing_started() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut bridge = looked(helm(d, None, Mode::Pilot).with_fonts(machine(d, NONE, &[])));
    std::fs::remove_file(d.join("ledger.db")).unwrap_or(());
    assert_eq!(bridge.submit("/fonts"), Ok(String::new()));
    let news = news(&mut bridge);
    let [Ok(told)] = news.as_slice() else {
        panic!("{news:?}");
    };
    assert!(told.contains("Korean text       missing"), "{told}");
    assert!(
        told.contains("/fonts install adds D2Coding (4.1 MB)"),
        "{told}"
    );
}
