//! Whether the commands of a run ran behind the shield.

use rusqlite::{Connection, OptionalExtension, params};
use theseus_lang::{Lang, Phrase};

use crate::proposals::words_column;
use crate::{Error, ExecutionId, Ledger, Result, Seq, SpendOf};

/// How the commands of a Task, a run or an execution stood to the shield: each by the last time
/// that it began.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shields {
    /// How many ran behind it.
    pub up: usize,
    /// How many ran without it, for it could not be had.
    pub without: usize,
    /// How many ran while the user had it off.
    pub off: usize,
    /// Why the last of those did.
    pub why: Option<Phrase>,
}

/// One time that the user turned the shield on or off here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShieldTurn {
    pub on: bool,
    /// What they typed or picked.
    pub how: String,
    pub at: String,
}

impl Shields {
    /// In words, for a page about the work. `None`: the shield was off all the time, which is how
    /// it is if nobody asks for it, or no command ran.
    pub fn told(&self, lang: Lang) -> Option<String> {
        if self.up + self.without == 0 {
            return None;
        }
        let of = self.up + self.without + self.off;
        let t = &lang.shield;
        let mut told = match self.up == of {
            true if of > 1 => t.told_all(of),
            _ => t.told_some(self.up, of),
        };
        if self.off > 0 {
            told = t.told_off(&told, self.off);
        }
        // one that ran again behind it has the reason of its first time on record too
        if let Some(why) = self.why.as_ref().filter(|_| self.without > 0) {
            told = t.told_without(&told, self.without, &why.is(lang));
        }
        Some(told)
    }
}

impl Ledger {
    /// The command of this call is about to begin behind the shield, or without it for the reason
    /// `without`.
    pub fn record_shield(&self, id: ExecutionId, seq: Seq, without: Option<&Phrase>) -> Result<()> {
        let tx = self.write()?;
        tx.execute(
            "INSERT INTO command_shields (execution_id, seq, up, why, words)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id.0,
                seq,
                without.is_none(),
                without.map(Phrase::en),
                without.and_then(Phrase::record)
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn record_shield_turn(&self, on: bool, how: &str) -> Result<()> {
        let tx = self.write()?;
        tx.execute(
            "INSERT INTO shield_turns (up, how) VALUES (?1, ?2)",
            params![on, how],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn last_shield_turn(&self) -> Result<Option<ShieldTurn>> {
        let sql = "SELECT up, how, at FROM shield_turns ORDER BY id DESC LIMIT 1";
        let turn = self.conn.query_row(sql, [], |r| {
            Ok(ShieldTurn {
                on: r.get(0)?,
                how: r.get(1)?,
                at: r.get(2)?,
            })
        });
        Ok(turn.optional()?)
    }

    pub fn shields_of(&self, of: SpendOf<'_>) -> Result<Shields> {
        shields_of(&self.conn, of)
    }
}

/// What is on record about the shield for the commands of a Task, a run or an execution.
pub fn shields_of(conn: &Connection, of: SpendOf<'_>) -> Result<Shields> {
    let (within, id) = match of {
        SpendOf::Execution(id) => ("execution_id = ?1", id.0),
        SpendOf::Run(id) => (
            "execution_id IN (SELECT execution_id FROM run_calls WHERE run_id = ?1)",
            id.0,
        ),
        SpendOf::Task(id) => (
            "execution_id IN (SELECT c.execution_id FROM run_calls c JOIN runs r ON r.id = c.run_id
             WHERE r.task_id = ?1)",
            id.0,
        ),
        SpendOf::Day(_) => return Err(Error::Invalid("a day has no shield of its own".into())),
    };
    let last = |column: &str| {
        format!(
            "(SELECT {column} FROM command_shields WHERE {within} AND up = 0
              ORDER BY id DESC LIMIT 1)"
        )
    };
    let sql = format!(
        "SELECT coalesce(sum(s.up), 0), coalesce(sum(1 - s.up), 0), coalesce(sum(s.id IS NULL), 0),
           {}, {}
         FROM journal j LEFT JOIN command_shields s
           ON s.id = (SELECT max(id) FROM command_shields
                      WHERE execution_id = j.execution_id AND seq = j.seq)
         WHERE j.fn = 'sh' AND j.{within}",
        last("why"),
        last(words_column(conn, "command_shields")?)
    );
    Ok(conn.query_row(&sql, [id], |r| {
        let count = |i| r.get::<_, i64>(i).map(|n| n.max(0) as usize);
        let (why, words): (Option<String>, Option<String>) = (r.get(3)?, r.get(4)?);
        Ok(Shields {
            up: count(0)?,
            without: count(1)?,
            off: count(2)?,
            why: why.map(|why| Phrase::recorded(why, words.as_deref())),
        })
    })?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_says_what_is_on_record_and_nothing_when_it_was_off() {
        let told = |up, without, off, why: Option<&str>| {
            let why = why.map(Phrase::from);
            Shields {
                up,
                without,
                off,
                why,
            }
            .told(Lang::En)
        };
        assert_eq!(told(0, 0, 0, None), None);
        assert_eq!(told(0, 0, 9, None), None);
        assert_eq!(told(1, 0, 0, None).unwrap(), "up for 1 of 1 command");
        assert_eq!(told(3, 0, 0, None).unwrap(), "up for all 3 commands");
        assert_eq!(
            told(2, 1, 4, Some("No bwrap.")).unwrap(),
            "up for 2 of 7 commands, off for 4, on without effect for 1: No bwrap."
        );
    }

    #[test]
    fn what_was_said_about_the_shield_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let l = Ledger::open(&dir.path().join("ledger.sqlite")).unwrap();
        assert_eq!(l.last_shield_turn().unwrap(), None);
        l.record_shield_turn(true, "/shield on").unwrap();
        l.record_shield_turn(false, "/shield off").unwrap();
        let last = l.last_shield_turn().unwrap().unwrap();
        assert_eq!((last.on, last.how.as_str()), (false, "/shield off"));
        for sql in ["UPDATE shield_turns SET up = 1", "DELETE FROM shield_turns"] {
            assert!(l.conn.execute(sql, []).is_err(), "{sql}");
        }
    }
}
