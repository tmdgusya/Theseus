//! What was agreed about a piece of work (`spec/Briefing.tla`): what the sovereign said, in their
//! words, and what was added to it. It is written down with the Task and never changes.

use rusqlite::{Connection, params};
use serde_json::Value;

use crate::proposals::has_table;
use crate::{Ledger, MessageId, Result, TaskId};

/// Words of the sovereign, and the message they are from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quoted {
    pub words: String,
    pub message: MessageId,
    /// They pasted them, or some of them, into that message.
    pub pasted: bool,
}

/// What a Task is offered with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brief {
    pub said: Vec<Quoted>,
    /// By Theseus; for a part, by the crew that split it off.
    pub added: Vec<String>,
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

impl Spoken {
    fn leave_out(&mut self, paste: &str) {
        // what stood around it is not one sentence without it
        let whole = paste.trim();
        if self.text.contains(whole) {
            self.text = self.text.replace(whole, "\n");
            return;
        }
        let lines = paste.lines().map(str::trim);
        for line in lines.filter(|l| l.contains(char::is_alphanumeric)) {
            self.text = self.text.replace(line, "\n");
        }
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
                let from = |p: &String| is_own(p) && (p.contains(&*words) || words.contains(&**p));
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

    /// What the sovereign said in `conversation`, oldest first. It may be quoted as their words.
    pub fn spoken(&self, conversation: TaskId) -> Result<Vec<Spoken>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, text FROM talk WHERE conversation = ?1 AND kind = 'said' ORDER BY id",
        )?;
        let rows = stmt.query_map([conversation.0], |r| {
            Ok(Spoken {
                message: MessageId(r.get(0)?),
                text: r.get(1)?,
                pasted: Vec::new(),
            })
        })?;
        let mut spoken: Vec<Spoken> = rows.collect::<rusqlite::Result<_>>()?;
        for m in &mut spoken {
            let (own, read) = self.pasted(m.message)?.into_iter().partition(|p| is_own(p));
            let read: Vec<String> = read;
            read.iter().for_each(|paste| m.leave_out(paste));
            m.pasted = own;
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
