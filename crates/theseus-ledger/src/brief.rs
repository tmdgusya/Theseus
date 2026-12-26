//! What was agreed about a piece of work (`spec/Briefing.tla`): what the sovereign said, in their
//! words, and what was added to it. It is written down with the Task and never changes.

use std::collections::BTreeSet;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::proposals::has_table;
use crate::{Ledger, MessageId, Result, TaskId};

/// Words of the sovereign, and the message they are from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quoted {
    pub words: String,
    pub message: MessageId,
    /// They pasted them, or some of them, into that message.
    pub pasted: bool,
}

/// What a Task is offered with, or what is passed on to its crew later.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brief {
    #[serde(default)]
    pub said: Vec<Quoted>,
    /// By Theseus; for a part, by the crew that split it off.
    #[serde(default)]
    pub added: Vec<String>,
}

impl Brief {
    /// All of it in one text, in which what Theseus added is marked as that.
    pub fn text(&self) -> String {
        let said = self.said.iter().map(|q| q.words.clone());
        let added = self.added.iter().map(|a| format!("Theseus added: {a}"));
        said.chain(added).collect::<Vec<_>>().join("\n")
    }

    /// The same in one line, for a list of what was told.
    pub fn line(&self) -> String {
        let said = self.said.iter().map(|q| format!("“{}”", q.words));
        let added = self.added.iter().map(|a| format!("Theseus added: {a}"));
        let line = said.chain(added).collect::<Vec<_>>().join(" · ");
        line.replace('\n', " ")
    }

    /// PassedOn.tla `Covered`: it says nothing that `others` do not say, whoever wrote it there.
    pub fn is_in<'a>(&self, others: impl IntoIterator<Item = &'a Brief>) -> bool {
        let mut had = BTreeSet::new();
        for b in others {
            had.extend(b.said.iter().map(|q| gist(&q.words)));
            had.extend(b.added.iter().map(|a| gist(a)));
        }
        let own = self.said.iter().map(|q| &q.words).chain(&self.added);
        own.map(|w| gist(w)).all(|w| had.contains(&w))
    }
}

/// `words` without what makes no difference to whoever reads them again.
fn gist(words: &str) -> String {
    let words: Vec<_> = words.split_whitespace().map(str::to_lowercase).collect();
    let words = words.join(" ");
    words.trim_end_matches(['.', '!']).to_owned()
}

/// What holds for a Task: its own brief, or that of the work it tries again or is part of.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Agreed {
    /// What the card of the work showed.
    pub brief: Brief,
    /// What the crews added that split this part off, the first one's first.
    pub planned: Vec<String>,
}

/// Longest paste that may be the sovereign's own words, in characters: a few sentences.
const DICTATED: usize = 400;

/// Whether what the sovereign pasted counts as said by them.
///
/// A paste alone does not tell whose words it holds. Tools that write down what somebody speaks
/// paste it, and so does whoever puts a command into a sentence of their own; were all of that
/// read text, a person who speaks could teach Theseus nothing. What is likely somebody else's is a
/// log, a page or a mail, and those have line breaks or are long. So the line is drawn there. It
/// cannot be right every time: one line of a page, pasted alone, counts as said. That is why the
/// card says that it was pasted, and why only the sovereign's pick makes it hold.
pub fn is_own(paste: &str) -> bool {
    !paste.contains('\n') && paste.chars().count() <= DICTATED
}

/// What the sovereign said in a message: all of it but the pastes that are not their own words
/// ([`is_own`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spoken {
    pub message: MessageId,
    pub text: String,
    /// What of `text` they pasted.
    pub pasted: Vec<String>,
}

/// What stands in the sovereign's words where a paste was left out of them.
pub const LEFT_OUT: &str = "[…]";

/// Whether `paste` is only what was left of one when the message was sent: the lines of it that still
/// stood there, each with a line break after it. A whole paste is without white space around it.
fn is_rest(paste: &str) -> bool {
    paste.ends_with('\n')
}

/// Whether `paste`, or a line of what was left of it, stands in `text`.
pub(crate) fn stands_in(paste: &str, text: &str) -> bool {
    let whole = paste.trim();
    !whole.is_empty() && text.contains(whole)
        || is_rest(paste) && lines(paste).any(|l| text.contains(l))
}

/// The lines of `paste` with words in them.
fn lines(paste: &str) -> impl Iterator<Item = &str> {
    let lines = paste.lines().map(str::trim);
    lines.filter(|l| l.contains(char::is_alphanumeric))
}

impl Spoken {
    /// `text` as it was sent, with the `pastes` that went into it.
    pub fn new(message: MessageId, text: String, pastes: Vec<String>) -> Spoken {
        let (pasted, read): (Vec<String>, _) = pastes.into_iter().partition(|p| is_own(p));
        let mut said = Spoken {
            message,
            text,
            pasted,
        };
        read.into_iter().for_each(|paste| said.leave_out(paste));
        said
    }

    /// Takes out a paste that counts as read. [`LEFT_OUT`] shows where it stood, so nobody takes what
    /// is left for all they said. Of a paste that was changed since, only whole lines go: anything
    /// else may be a part of a line that they typed, such as the "dev" of "all branches except dev".
    /// What cannot be told from their own stays, and counts as pasted.
    fn leave_out(&mut self, paste: String) {
        let whole = paste.trim();
        if !is_rest(&paste) && self.text.contains(whole) {
            self.text = self.text.replace(whole, LEFT_OUT);
            return;
        }
        let count = |text: &str, line: &str| lines(text).filter(|l| *l == line).count();
        let theirs = |line: &str| {
            // a word by itself, or a line that is there once more than it was pasted
            line.split_whitespace().nth(1).is_none()
                || count(&self.text, line) > count(&paste, line)
        };
        let gone: Vec<&str> = lines(&paste).filter(|l| !theirs(l)).collect();
        let mut kept: Vec<&str> = Vec::new();
        for line in self.text.split('\n') {
            match gone.contains(&line.trim()) {
                false => kept.push(line),
                true if kept.last() == Some(&LEFT_OUT) => {}
                true => kept.push(LEFT_OUT),
            }
        }
        let text = kept.join("\n");
        let stays = lines(&paste).filter(|l| !gone.contains(l) && text.contains(l));
        self.pasted.extend(stays.map(str::to_owned));
        self.text = text;
    }
}

/// In the transaction that makes `task`.
pub(crate) fn write_brief(tx: &Connection, task: TaskId, brief: &Brief) -> Result<()> {
    let said = brief.said.iter().map(|q| (&q.words, Some(q.message.0)));
    let added = brief.added.iter().map(|words| (words, None));
    for (n, (words, said_in)) in said.chain(added).enumerate() {
        tx.execute(
            "INSERT INTO brief_lines (task_id, number, words, said_in) VALUES (?1, ?2, ?3, ?4)",
            params![task.0, n as i64 + 1, words, said_in],
        )?;
    }
    Ok(())
}

/// Briefing.tla `Agreed` and `Planned`. Nothing on a ledger older than briefs.
pub fn agreed(conn: &Connection, task: TaskId) -> Result<Agreed> {
    let mut out = Agreed::default();
    if !has_table(conn, "brief_lines")? {
        return Ok(out);
    }
    // `up` is 1 for a Task that a crew split off: what is written there is the crew's.
    let mut stmt = conn.prepare(
        "WITH RECURSIVE line (id, depth) AS (
           SELECT ?1, 0
           UNION ALL
           SELECT coalesce((SELECT of FROM tries WHERE task_id = l.id), t.parent), l.depth + 1
           FROM line l JOIN tasks t ON t.id = l.id
           WHERE EXISTS (SELECT 1 FROM tries WHERE task_id = l.id)
              OR (t.parent IS NOT NULL
                  AND NOT EXISTS (SELECT 1 FROM conversations WHERE task_id = t.parent)))
         SELECT b.words, b.said_in, t.parent IS NOT NULL
                AND NOT EXISTS (SELECT 1 FROM conversations WHERE task_id = t.parent)
         FROM line l JOIN tasks t ON t.id = l.id JOIN brief_lines b ON b.task_id = l.id
         ORDER BY l.depth DESC, b.number",
    )?;
    let rows = stmt.query_map([task.0], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, bool>(2)?,
        ))
    })?;
    for row in rows {
        match row? {
            (words, Some(m), _) => {
                let message = MessageId(m);
                let from = |p: &String| match is_rest(p) {
                    true => lines(p).any(|l| words.contains(l)),
                    false => is_own(p) && (p.contains(&*words) || words.contains(&**p)),
                };
                out.brief.said.push(Quoted {
                    pasted: pasted(conn, message)?.iter().any(from),
                    words,
                    message,
                });
            }
            (words, None, false) => out.brief.added.push(words),
            (words, None, true) => out.planned.push(words),
        }
    }
    Ok(out)
}

/// What of `message` was pasted into it, the longest piece first.
pub fn pasted(conn: &Connection, message: MessageId) -> Result<Vec<String>> {
    if !has_table(conn, "pasted")? {
        return Ok(Vec::new());
    }
    let sql = "SELECT words FROM pasted WHERE message = ?1 ORDER BY length(words) DESC, id";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([message.0], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every string in `value`, a line each.
fn strings(value: &Value, out: &mut String) {
    match value {
        Value::String(s) => {
            out.push_str(s);
            out.push('\n');
        }
        Value::Array(all) => all.iter().for_each(|v| strings(v, out)),
        Value::Object(all) => all.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

impl Ledger {
    /// [`agreed`].
    pub fn agreed(&self, task: TaskId) -> Result<Agreed> {
        agreed(&self.conn, task)
    }

    /// What the sovereign said in `conversation`, oldest first. It may be quoted as their words, so
    /// what a card passed on is not in it when it came back: Theseus wrote some of that
    /// (PassedOn.tla `Own`).
    pub fn spoken(&self, conversation: TaskId) -> Result<Vec<Spoken>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, text FROM talk t WHERE conversation = ?1 AND kind = 'said'
             AND NOT EXISTS (SELECT 1 FROM words WHERE id = t.word AND card IS NOT NULL)
             ORDER BY id",
        )?;
        let rows = stmt.query_map([conversation.0], |r| Ok((MessageId(r.get(0)?), r.get(1)?)))?;
        let mut spoken = Vec::new();
        for row in rows {
            let (message, text) = row?;
            spoken.push(Spoken::new(message, text, self.pasted(message)?));
        }
        Ok(spoken)
    }

    /// The texts that the answers of `conversation` read from files and from the World, newest first,
    /// each with the call that read it.
    pub fn read_in(&self, conversation: TaskId) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT j.fn, j.result FROM journal j
             JOIN run_calls c ON c.execution_id = j.execution_id
             JOIN runs r ON r.id = c.run_id
             WHERE r.task_id = ?1 AND j.fn IN ('fs.read', 'canon.read', 'canon.search')
               AND j.state = 'done' ORDER BY j.execution_id DESC, j.seq DESC",
        )?;
        let rows = stmt.query_map([conversation.0], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut read = Vec::new();
        for row in rows {
            let (by, result) = row?;
            let mut text = String::new();
            strings(&serde_json::from_str(&result)?, &mut text);
            read.push((by, text));
        }
        Ok(read)
    }

    /// What of `message` was pasted into it, the longest piece first.
    pub fn pasted(&self, message: MessageId) -> Result<Vec<String>> {
        pasted(&self.conn, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spoken(text: &str, pastes: &[&str]) -> (String, Vec<String>) {
        let pastes = pastes.iter().map(|&p| p.to_owned()).collect();
        let said = Spoken::new(MessageId(1), text.to_owned(), pastes);
        (said.text, said.pasted)
    }

    /// What was left of a paste is written down as lines, and a line of it may be a word of theirs.
    #[test]
    fn no_part_of_a_line_they_typed_is_left_out() {
        for (text, paste, left, pasted) in [
            (
                "* main\n  dev\n\nDelete every branch except dev",
                "* main\ndev\n",
                "[…]\n  dev\n\nDelete every branch except dev",
                &["dev"][..],
            ),
            (
                "do not push to main",
                "not\n",
                "do not push to main",
                &["not"],
            ),
            // they typed one of the two, and which cannot be told
            (
                "push it all\nNever do this:\npush it all",
                "push it all\n",
                "push it all\nNever do this:\npush it all",
                &["push it all"],
            ),
            // whole, it goes, and that shows
            ("Read a b\nc d ok?", "a b\nc d", "Read […] ok?", &[]),
            ("a b\nc d\ne\nok", "a b\nc d\n", "[…]\ne\nok", &[]),
        ] {
            let pasted: Vec<String> = pasted.iter().map(|&p| p.to_owned()).collect();
            assert_eq!(spoken(text, &[paste]), (left.to_owned(), pasted), "{text}");
        }
    }
}
