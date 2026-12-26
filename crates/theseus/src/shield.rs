//! The user's side of the shield (`world/decisions/2026-12-26-shield-for-crews.md`): where it is
//! turned on and off, and how it is spoken of. It is off until the user turns it on, and only
//! their own configuration counts, which a crew behind the shield cannot write.

use std::path::Path;

use theseus_host::ledger::Ledger;
use theseus_host::shield::{Shield, State, Why};
use theseus_lang::Phrase;
use theseus_tui::Reply;

use crate::config::{self, Unedited, put, replace, users_own};
use crate::ship;
use crate::words::Wrong;

/// From now on the user's own file decides, and is looked at again before each command.
pub fn follow() -> Result<(), String> {
    match users_own() {
        Some(file) => Shield::ours().follow(&file),
        None => Ok(()),
    }
}

/// Names the ledger at `db` as one of Theseus's own things, and the ship that is in no project when
/// this is another one.
pub fn keep(db: &Path) {
    let shield = Shield::ours();
    shield.ledger(db);
    let home = ship::home().and_then(|h| h.canonicalize().ok());
    let here = std::path::absolute(db).ok();
    let here = here.and_then(|db| db.parent()?.canonicalize().ok());
    if let Some(home) = home.filter(|home| here.is_none_or(|h| !h.starts_with(home))) {
        shield.folder(&home);
    }
}

/// `/shield on` and `/shield off`, by whatever way the user said it. It is so for every window and
/// every project of theirs, and stays so until they say otherwise.
pub fn turn(on: bool, db: &Path, how: &str) -> Reply {
    let file = users_own().ok_or_else(|| Phrase::of(|l| l.shield.no_home))?;
    turn_in(&file, on, db, how)
}

fn turn_in(file: &Path, on: bool, db: &Path, how: &str) -> Reply {
    let at = |why: Phrase| Phrase::at(file.display(), why);
    let text = config::text(file).map_err(|e| at(e.into()))?;
    let set = put(&text, "crew", &["shield"], on).map_err(|e| {
        at(match e {
            Unedited::Broken(_) => Phrase::of(|l| l.shield.broken),
            Unedited::NoTable => Phrase::of(|l| l.shield.no_table),
        })
    })?;
    replace(file, &set).map_err(|e| at(e.into()))?;
    let kept = || -> Result<(), Wrong> { Ok(Ledger::open(db)?.record_shield_turn(on, how)?) };
    if db.exists()
        && let Err(why) = kept()
    {
        // it is so already, and only the record of who said it is missing
        let said = said(on);
        return Err(Phrase::with(|lang| {
            lang.shield.unsaid(&said.is(lang), &why.why.is(lang))
        }));
    }
    Ok(said(on))
}

fn said(on: bool) -> Phrase {
    let shield = Shield::ours();
    if !on {
        shield.wanted();
        return Phrase::of(|l| l.shield.turned_off);
    }
    // it is said here why not, so nobody else has to
    match shield.settle_unheard() {
        // a card has room for three lines
        State::Up => Phrase::of(|l| l.shield.turned_on),
        State::Down(why) => down(&why),
        State::Trying | State::Off => Phrase::of(|l| l.shield.trying),
    }
}

/// What the user hears once when it is on and cannot be had.
pub fn down(why: &Why) -> Phrase {
    let said = why.said();
    Phrase::with(|lang| {
        let t = &lang.shield;
        match why.help {
            Some(_) => t.down(&t.again(&said.is(lang))),
            None => t.down(&said.is(lang)),
        }
    })
}

/// `/shield`: how it stands, what it keeps, and what is left open.
pub fn describe(db: &Path) -> Phrase {
    let shield = Shield::ours();
    let state = match shield.settle_unheard() {
        State::Off => {
            return Phrase::with(|lang| {
                let t = &lang.shield;
                format!("{}\n\n{} {}\n\n{}", t.is_off, t.with_it, t.limits, t.how_on)
            });
        }
        State::Up => Phrase::of(|l| l.shield.is_up),
        State::Down(why) => down(&why),
        State::Trying => Phrase::of(|l| l.shield.trying),
    };
    let since = (db.exists().then(|| Ledger::open(db).ok()).flatten())
        .and_then(|l| l.last_shield_turn().ok().flatten())
        .filter(|turn| turn.on)
        .map(|t| {
            let at = chrono::DateTime::parse_from_rfc3339(&t.at);
            let at = at.map(|at| at.with_timezone(&chrono::Local));
            let at = at.map_or(t.at, |at| at.format("%Y-%m-%d %H:%M").to_string());
            (at, t.how)
        });
    let kept = shield.kept();
    Phrase::with(|lang| {
        let t = &lang.shield;
        let mut out = state.is(lang).to_owned();
        if let Some((at, how)) = &since {
            out += &format!(" {}", t.since(at, how));
        }
        let mut list = |title: &str, lines: Vec<String>| {
            out += &format!("\n\n{title}");
            lines.iter().for_each(|line| out += &format!("\n- {line}"));
        };
        list(
            t.keeps,
            kept.iter().map(|k| k.display().to_string()).collect(),
        );
        let gaps = shield.gaps(lang);
        if !gaps.is_empty() {
            list(t.open_anyway, gaps);
        }
        out + &format!(
            "\n\n{} {}\n\n{}\n\n{}",
            t.limits, t.outside, t.not_behind, t.how_off
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_is_put_where_it_belongs_and_nothing_else_changes() {
        for (text, on, becomes) in [
            ("", true, "[crew]\nshield = true\n"),
            (
                "# mine\n[bridge]\nautonomy = \"auto\" # as I like it\n",
                true,
                "# mine\n[bridge]\nautonomy = \"auto\" # as I like it\n\n[crew]\nshield = true\n",
            ),
            (
                "[crew]\nshield = true # for now\n\n[budget]\n",
                false,
                "[crew]\nshield = false # for now\n\n[budget]\n",
            ),
            (
                "crew = { shield = false }\n",
                true,
                "crew = { shield = true }\n",
            ),
        ] {
            assert_eq!(put(text, "crew", &["shield"], on).ok().unwrap(), becomes);
        }
        assert!(put("crew = 3\n", "crew", &["shield"], true).is_err());
    }

    #[test]
    fn who_turned_it_is_on_record_and_a_broken_file_stays_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let (file, db) = (dir.path().join("t/config.toml"), dir.path().join("l.db"));
        let says = || theseus_host::shield::read_setting(&file).unwrap();
        // before there is a ledger there is nowhere to write who said so
        turn_in(&file, true, &db, "/shield on").unwrap();
        assert!(says() && !db.exists());
        drop(Ledger::open(&db).unwrap());
        turn_in(&file, false, &db, "/shield off").unwrap();
        assert!(!says());
        let last = Ledger::open(&db).unwrap().last_shield_turn().unwrap();
        let last = last.unwrap();
        assert_eq!((last.on, last.how.as_str()), (false, "/shield off"));
        std::fs::write(&file, "[crew\n").unwrap();
        let why = turn_in(&file, true, &db, "/shield on").unwrap_err();
        assert!(why.en().contains("mend it"), "{why:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[crew\n");
    }
}
