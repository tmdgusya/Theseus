//! The cards of the conversation: what the bridge can do, offered by Theseus for the sovereign to
//! choose (`spec/ConversationActs.tla`). Read from the ledger, words and all, as they were shown.

use rusqlite::{Connection, params};
use theseus_ledger::{ActOption, ExecutionId, OfferId};

use crate::reader::{collect, has_table, parse_options};

#[derive(Debug, Clone, PartialEq)]
pub struct Act {
    pub id: OfferId,
    pub options: Vec<ActOption>,
    /// It only shows something, so there is nothing to decide.
    pub look: bool,
    pub state: State,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Open,
    /// A later answer offered something else.
    Passed,
    Declined,
    /// What was chosen and what came of it; `None`: nobody knows.
    Chosen(usize, Option<Result<String, String>>),
}

/// What an option does, in a line: with the words it passes on, when it does.
pub(crate) fn says(o: &ActOption) -> String {
    match &o.tells {
        Some(t) => format!("{}: {}", o.says, t.brief.line()),
        None => o.says.clone(),
    }
}

/// The execution whose script put a card in the conversation.
pub fn offered_by(conn: &Connection, offer: OfferId) -> Option<ExecutionId> {
    let sql = "SELECT execution FROM action_offers WHERE id = ?1";
    conn.query_row(sql, [offer.0], |r| r.get(0).map(ExecutionId))
        .ok()
}

/// What the cards of `execution` offered, what was decided about each and what came of it, for its
/// why chain.
pub fn told(conn: &Connection, execution: ExecutionId) -> Vec<String> {
    let rows = |conn| -> rusqlite::Result<Vec<String>> {
        if !has_table(conn, "action_offers")? {
            return Ok(Vec::new());
        }
        collect(
            conn,
            "SELECT o.id, o.options, o.look, c.offer IS NOT NULL, c.option, r.text, r.ok
             FROM action_offers o LEFT JOIN action_choices c ON c.offer = o.id
             LEFT JOIN action_outcomes r ON r.offer = o.id WHERE o.execution = ?1 ORDER BY o.id",
            [execution.0],
            |r| {
                let options = parse_options(1, &r.get::<_, String>(1)?)?;
                let all: Vec<String> = options.iter().map(says).collect();
                let chosen = r.get::<_, Option<usize>>(4)?.and_then(|n| options.get(n));
                let came = match (r.get::<_, Option<String>>(5)?, r.get::<_, Option<bool>>(6)?) {
                    (None, _) => "nobody knows how it went".to_owned(),
                    (Some(t), Some(false)) => format!("it was refused: {t}"),
                    (Some(t), _) if t.is_empty() => "it was done".into(),
                    (Some(t), _) => t,
                };
                let then = match chosen {
                    _ if r.get(2)? => "to look at".to_owned(),
                    Some(o) if o.tells.is_some() => format!("you chose “{}” · {came}", o.button),
                    Some(o) => format!("you chose “{}” ({}) · {came}", o.button, o.line),
                    None if r.get(3)? => "you said not now".into(),
                    None => "not decided".into(),
                };
                let id = OfferId(r.get(0)?);
                Ok(format!("{id} · {} · {then}", all.join(" / ")))
            },
        )
    };
    rows(conn).unwrap_or_default()
}

/// The cards offered in answer to line `message` of the conversation, oldest first.
pub fn read(conn: &Connection, message: i64) -> rusqlite::Result<Vec<Act>> {
    if !has_table(conn, "action_offers")? {
        return Ok(Vec::new());
    }
    collect(
        conn,
        "SELECT o.id, o.options, o.look, c.offer IS NOT NULL, c.option, r.ok, r.text,
           EXISTS (SELECT 1 FROM action_offers later WHERE later.conversation = o.conversation
                   AND later.message > o.message AND NOT later.look)
         FROM action_offers o LEFT JOIN action_choices c ON c.offer = o.id
         LEFT JOIN action_outcomes r ON r.offer = o.id
         WHERE o.message = ?1 ORDER BY o.id",
        params![message],
        |r| {
            let came = match r.get::<_, Option<bool>>(5)? {
                None => None,
                Some(true) => Some(Ok(r.get(6)?)),
                Some(false) => Some(Err(r.get(6)?)),
            };
            let decided: bool = r.get(3)?;
            Ok(Act {
                id: OfferId(r.get(0)?),
                options: parse_options(1, &r.get::<_, String>(1)?)?,
                look: r.get(2)?,
                state: match r.get::<_, Option<i64>>(4)? {
                    Some(n) => State::Chosen(usize::try_from(n).unwrap_or(0), came),
                    None if decided => State::Declined,
                    None if r.get(7)? => State::Passed,
                    None => State::Open,
                },
            })
        },
    )
}
