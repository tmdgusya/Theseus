//! The user's side of the shield (`world/decisions/2026-12-26-shield-for-crews.md`): where it is
//! turned on and off, and how it is spoken of. It is off until the user turns it on, and only
//! their own configuration counts, which a crew behind the shield cannot write.

use std::path::Path;

use theseus_host::ledger::{Ledger, files};
use theseus_host::shield::{Shield, State, Why};
use theseus_tui::Reply;
use toml_edit::{DocumentMut, Item, Table, Value};

use crate::config::users_own;
use crate::connect::replace;
use crate::ship;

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
    let file = users_own().ok_or("I do not know where your settings are, for HOME is not set")?;
    turn_in(&file, on, db, how)
}

fn turn_in(file: &Path, on: bool, db: &Path, how: &str) -> Reply {
    let text = match files::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let set = set(&text, on).map_err(|why| format!("{}: {why}", file.display()))?;
    replace(file, &set).map_err(|e| format!("{}: {e}", file.display()))?;
    if db.exists() {
        let ledger = Ledger::open(db).map_err(|e| e.to_string());
        let kept = ledger.and_then(|l| l.record_shield_turn(on, how).map_err(|e| e.to_string()));
        // it is so already, and only the record of who said it is missing
        kept.map_err(|e| format!("{} It could not be written down who said so: {e}", said(on)))?;
    }
    Ok(said(on))
}

/// `text` with the setting in it, and everything else as the user wrote it.
fn set(text: &str, on: bool) -> Result<String, String> {
    let doc = text.parse::<DocumentMut>();
    let mut doc = doc.map_err(|_| "it is not TOML that I can read; mend it there first")?;
    let crew = doc
        .entry("crew")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .ok_or("`crew` is not a table")?;
    let mut value = Value::from(on);
    // a comment behind the old value stays behind the new one
    if let Some(old) = crew.get("shield").and_then(Item::as_value) {
        *value.decor_mut() = old.decor().clone();
    }
    crew.insert("shield", Item::Value(value));
    Ok(doc.to_string())
}

/// What a crew still can do with the shield up, in the words that every answer about it ends with.
const LIMITS: &str = "It keeps accidents and direct tries out. It is no wall against a program \
    made to break out, and the rest of your computer is as open to crews as before.";

fn said(on: bool) -> String {
    let shield = Shield::ours();
    if !on {
        shield.wanted();
        return "The shield is off. What crews run from now on can change whatever you can, my \
                records and settings too. A command that is running goes on behind it until it is \
                done."
            .into();
    }
    // it is said here why not, so nobody else has to
    match shield.settle_unheard() {
        // a card has room for three lines
        State::Up => "The shield is up. What crews run from now on cannot change my records, \
                      settings or program, nor read your sign-ins; what runs already goes on as it \
                      began. It stops accidents, not a program made to break out. /shield off ends \
                      it."
        .into(),
        State::Down(why) => down(&why),
        State::Trying | State::Off => "The shield is on, and I am still trying it.".into(),
    }
}

/// What the user hears once when it is on and cannot be had.
pub fn down(why: &Why) -> String {
    let again = match why.help {
        Some(_) => " When that is done, say /shield on and I try again.",
        None => "",
    };
    format!(
        "The shield is on, but the commands of crews run without it. {why}{again} The file calls of \
         crews are kept from what is mine either way."
    )
}

/// `/shield`: how it stands, what it keeps, and what is left open.
pub fn describe(db: &Path) -> String {
    let shield = Shield::ours();
    let state = match shield.settle_unheard() {
        State::Off => {
            return format!(
                "The shield is off, which is how I start: what crews run can change whatever you \
                 can.\n\nWith it on, their commands cannot change my records, my settings or my \
                 program, and cannot read your sign-ins. {LIMITS}\n\n\
                 /shield on turns it on, in every window and project of yours, until you turn it \
                 off."
            );
        }
        State::Up => "The shield is up: what crews run can read my records, and cannot change \
                      them."
            .to_owned(),
        State::Down(why) => down(&why),
        State::Trying => "The shield is on, and I am still trying it.".into(),
    };
    let since = (db.exists().then(|| Ledger::open(db).ok()).flatten())
        .and_then(|l| l.last_shield_turn().ok().flatten())
        .filter(|turn| turn.on)
        .map_or_else(String::new, |t| {
            let at = chrono::DateTime::parse_from_rfc3339(&t.at);
            let at = at.map(|at| at.with_timezone(&chrono::Local));
            let at = at.map_or(t.at, |at| at.format("%Y-%m-%d %H:%M").to_string());
            format!(" You turned it on at {at} ({}).", t.how)
        });
    let mut out = format!("{state}{since}\n\nIt keeps:\n");
    for path in shield.kept() {
        out.push_str(&format!("- {}\n", path.display()));
    }
    let gaps = shield.gaps();
    if !gaps.is_empty() {
        out.push_str("\nThis is open all the same:\n");
        for gap in gaps {
            out.push_str(&format!("- {gap}\n"));
        }
    }
    out.push_str(&format!(
        "\n{LIMITS} A program that a command puts in your path or into your shell's settings runs \
         outside of it when you start it.\n\n\
         What does not work behind it: sudo, a program that makes a sandbox of its own (Chrome \
         does, unless it is started with --no-sandbox), and what asks your session for something \
         (systemctl --user, the keyring).\n\n\
         /shield off turns it off. So does `shield = false` under `[crew]` in \
         ~/.config/theseus/config.toml; the same line in a project's own file does nothing."
    ));
    out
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
            assert_eq!(set(text, on).unwrap(), becomes);
        }
        assert!(set("[crew\n", true).unwrap_err().contains("mend it"));
        assert!(set("crew = 3\n", true).is_err());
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
        assert!(why.contains("mend it"), "{why}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[crew\n");
    }
}
