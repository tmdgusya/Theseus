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
    assert_eq!(text.en(), "Korean and symbols may show as boxes.");
    assert_eq!(yes.en(), "Get a font");
    assert!(
        !d.join("home/.local").exists(),
        "nothing is written before the pick"
    );

    assert_eq!(bridge.pick_fonts(false), Ok(Phrase::default()));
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
    assert!(matches!(bridge.fonts(), Some(Line::Offer { yes, .. }) if yes.en() == "Show how"));
    let refused = bridge.submit("/fonts install").unwrap_err();
    assert!(refused.en().contains("your own computer"), "{refused:?}");
    assert!(
        bridge
            .moot("/fonts install")
            .unwrap()
            .en()
            .contains("your own computer")
    );
    let how = bridge.pick_fonts(true).unwrap();
    assert!(
        how.en().contains("naver/d2-coding-font") && how.en().contains("theseus fonts install"),
        "{how:?}"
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
        why.en().contains("fontconfig") && why.en().ends_with("/fonts install tries again."),
        "{why:?}"
    );

    // where nothing is missing the card says that instead of offering it
    let whole = looked(helm(d, None, Mode::Pilot).with_fonts(machine(d, ALL, &[])));
    let moot = whole.moot("/fonts install").unwrap();
    assert_eq!(moot.en(), "every character has a font here already");
}

#[test]
fn asking_what_is_missing_needs_nothing_started() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut bridge = looked(helm(d, None, Mode::Pilot).with_fonts(machine(d, NONE, &[])));
    std::fs::remove_file(d.join("ledger.db")).unwrap_or(());
    assert_eq!(bridge.submit("/fonts"), Ok(Phrase::default()));
    let news = news(&mut bridge);
    let [Ok(told)] = news.as_slice() else {
        panic!("{news:?}");
    };
    assert!(told.en().contains("Korean text       missing"), "{told:?}");
    assert!(
        told.en().contains("/fonts install adds D2Coding (4.1 MB)"),
        "{told:?}"
    );
}

/// `helm` once there is something to pick.
fn offered(helm: &mut Helm) -> Line {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(line) = Bridge::fonts(helm) {
            return line;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
}

fn loose_desk() -> crate::fonts::korean_tests::Desk {
    let desk = crate::fonts::korean_tests::desk("foot");
    desk.write("foot/foot.ini", "font=Wide Mono:size=13\n");
    desk
}

/// No model is connected in these two, so what is written gets no answer; it is read all the same.
#[test]
fn korean_is_brought_up_by_korean_and_changed_only_once_the_change_was_seen() {
    let dir = world(&[]);
    let d = dir.path();
    let desk = loose_desk();
    let config = desk.dir.path().join("home/.config/fontconfig");
    let mut bridge = looked(helm(d, None, Mode::Pilot).with_fonts(desk.machine.clone()));
    assert_eq!(Bridge::fonts(&mut bridge), None);
    let _ = bridge.submit("Tidy the notes");
    assert!(!lock(&bridge.fonts.as_ref().unwrap().state).read);

    let _ = bridge.submit("메모를 정리해줘");
    let Line::Card { text, more, yes } = offered(&mut bridge) else {
        panic!("not a card");
    };
    assert_eq!(
        text.en(),
        "Korean letters stand too far apart in this terminal."
    );
    assert_eq!((more.en(), yes.en()), ("", "See the fix"));
    assert_eq!(bridge.pick_fonts(true), Ok(Phrase::default()));
    let Line::Card { more, yes, .. } = offered(&mut bridge) else {
        panic!("not a card");
    };
    assert_eq!(yes.en(), "Set it for me");
    assert!(
        more.en().contains("99-theseus-korean-foot.conf"),
        "{more:?}"
    );
    assert!(more.en().contains("<string>Wide Mono</string>"), "{more:?}");
    assert!(
        more.en().contains("/fonts undo takes it all back"),
        "{more:?}"
    );
    assert!(!config.exists(), "seeing it changes nothing");
    assert!(!desk.machine.record_there());

    // what goes wrong is told, with how to try again (fontconfig is gone, so nothing is fetched)
    std::fs::remove_file(desk.dir.path().join("bin/fc-match")).unwrap();
    bridge.pick_fonts(true).unwrap();
    assert_eq!(Bridge::fonts(&mut bridge), None);
    let deadline = Instant::now() + Duration::from_secs(30);
    let why = loop {
        let bad = bridge.news().into_iter().find_map(|n| match n {
            Err(why) if why.en().starts_with("Nothing was changed") => Some(why),
            _ => None,
        });
        if let Some(why) = bad {
            break why;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    };
    assert!(why.en().ends_with("/fonts set tries again."), "{why:?}");
    assert!(!config.exists());
}

#[test]
fn who_leaves_korean_as_it_is_is_not_asked_again() {
    let dir = world(&[]);
    let d = dir.path();
    let mut desk = loose_desk();
    desk.machine.env.insert("LANG".into(), "ko_KR.UTF-8".into());
    let fresh = || helm(d, None, Mode::Pilot).with_fonts(desk.machine.clone());
    // who reads Korean sees it on the opening screen
    let mut bridge = fresh();
    let Line::Offer { yes, .. } = offered(&mut bridge) else {
        panic!("not on the opening screen");
    };
    assert_eq!(yes.en(), "See the fix");
    // written before it was answered, it goes on in the talk, and the next message ends it
    let _ = bridge.submit("안녕");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !matches!(offered(&mut bridge), Line::Card { .. }) {
        assert!(Instant::now() < deadline);
    }
    let _ = bridge.submit("또 안녕");
    assert_eq!(Bridge::fonts(&mut bridge), None);

    let mut bridge = fresh();
    offered(&mut bridge);
    assert_eq!(bridge.pick_fonts(false), Ok(Phrase::default()));
    let mut bridge = looked(fresh());
    let _ = bridge.submit("안녕");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(Bridge::fonts(&mut bridge), None);
    // asked for, it is shown all the same
    bridge.submit("/fonts set").unwrap();
    assert!(matches!(offered(&mut bridge), Line::Card { yes, .. } if yes.en() == "Set it for me"));
    let moot = bridge.moot("/fonts undo").unwrap();
    assert_eq!(moot.en(), "I have changed nothing for Korean letters here");
}

#[test]
fn once_it_is_set_korean_brings_up_nothing_after_a_restart() {
    let dir = world(&[]);
    let d = dir.path();
    let mut desk = loose_desk();
    let source = desk.source();
    crate::fonts::set_from(&desk.machine, "you, on the card", &source).unwrap();
    // neither for who reads Korean nor for who writes it
    for lang in ["en_US.UTF-8", "ko_KR.UTF-8"] {
        desk.machine.env.insert("LANG".into(), lang.into());
        let mut bridge = looked(helm(d, None, Mode::Pilot).with_fonts(desk.machine.clone()));
        assert_eq!(Bridge::fonts(&mut bridge), None);
        let _ = bridge.submit("한글");
        thread::sleep(Duration::from_millis(500));
        assert_eq!(Bridge::fonts(&mut bridge), None);
    }
}
