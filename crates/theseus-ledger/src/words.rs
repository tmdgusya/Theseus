//! What the sovereign says to a crew at work (`spec/Words.tla`). It is on record before anybody
//! hears it. A run hears each word to its work, or to the work it is part of or tries again, once
//! and in order: in its briefing, or in the commit before its model is asked again. A word after
//! which no crew spoke goes to Theseus when the work ends. They type it on the page of the work, or
//! pick a card that passes on what a talk settled (`spec/PassedOn.tla`).

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::brief::{agreed, pasted, stands_in};
use crate::proposals::has_table;
use crate::{
    ActOffer, Brief, EntryKind, Error, ExecutionId, Ledger, MessageId, OfferId, Result, RunId, Seq,
    TaskId, TaskStatus, Tells, WordId, append,
};

/// Longest word a crew is told, in characters, and what all words to one piece of work may take
/// together. They are told whole, and again to every run that begins later.
pub const MAX_WORD: usize = 6_000;
pub const MAX_WORDS: usize = 24_000;

/// Something the sovereign said to work under way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub id: WordId,
    /// The work they said it to.
    pub task: TaskId,
    /// All of it. In one that a card sent, what Theseus added is marked as that.
    pub text: String,
    /// What of `text` they pasted, the longest piece first.
    pub pasted: Vec<String>,
    pub at: String,
    /// `None`: they typed it to the crew.
    pub sent: Option<Sent>,
}

impl Word {
    /// It in one line, for a list of what was told.
    pub fn line(&self) -> String {
        match &self.sent {
            Some(sent) => sent.brief.line(),
            None => format!("“{}”", self.text),
        }
    }
}

/// The card whose pick sent a word, and what it showed (`spec/PassedOn.tla`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub card: OfferId,
    pub brief: Brief,
}

/// That a run heard a word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hearing {
    pub run: RunId,
    pub task: TaskId,
    pub at: String,
    /// The answer of its model that was the next one, from 1.
    pub step: u32,
    /// The run was told in its briefing.
    pub briefed: bool,
}

/// A word, and how far it came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub word: Word,
    /// The runs that heard it, the first one first.
    pub heard: Vec<Hearing>,
    /// A crew spoke after it.
    pub answered: bool,
    /// The message by which Theseus got it, as no crew had answered.
    pub passed: Option<MessageId>,
}

/// A Task and those above it: what it is part of or tries again, up to its offer.
pub(crate) const LINE: &str = "line (id) AS (
    SELECT ?1 UNION SELECT coalesce((SELECT of FROM tries WHERE task_id = t.id), t.parent)
    FROM line JOIN tasks t USING (id)
    WHERE EXISTS (SELECT 1 FROM tries WHERE task_id = t.id) OR t.parent IS NOT NULL)";

const COLUMNS: &str = "w.id, w.task_id, w.text, w.at, w.pasted, w.card,
    (SELECT json_extract(o.options, '$[' || c.option || '].tells')
     FROM action_choices c JOIN action_offers o ON o.id = c.offer WHERE c.offer = w.card)";

fn word_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Word> {
    Ok(Word {
        id: WordId(r.get(0)?),
        task: TaskId(r.get(1)?),
        text: r.get(2)?,
        at: r.get(3)?,
        pasted: r
            .get::<_, String>(4)
            .map(|p| serde_json::from_str(&p).unwrap_or_default())?,
        sent: match r.get::<_, Option<i64>>(5)? {
            Some(card) => Some(Sent {
                card: OfferId(card),
                brief: r
                    .get::<_, String>(6)
                    .map(|b| serde_json::from_str(&b).unwrap_or_default())?,
            }),
            None => None,
        },
    })
}

fn list(conn: &Connection, sql: &str, by: &[i64]) -> Result<Vec<Word>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(by), word_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Words.tla `Takes`: a crew is on `task` or will be, so what is said to it is heard.
pub fn takes_words(conn: &Connection, task: TaskId) -> Result<bool> {
    if !has_table(conn, "words")? {
        return Ok(false);
    }
    let sql = "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1 AND status = 'active')
        AND NOT EXISTS (SELECT 1 FROM stops WHERE task_id = ?1)
        AND NOT EXISTS (SELECT 1 FROM conversations WHERE task_id = ?1)
        AND NOT EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND origin <> 'waking')";
    Ok(conn.query_row(sql, [task.0], |r| r.get(0))?)
}

/// What was said to `task` and to the work above it so far, oldest first.
pub fn words_to(conn: &Connection, task: TaskId) -> Result<Vec<Word>> {
    if !has_table(conn, "words")? {
        return Ok(Vec::new());
    }
    let sql = format!(
        "WITH RECURSIVE {LINE} SELECT {COLUMNS} FROM words w WHERE w.task_id IN line ORDER BY w.id"
    );
    list(conn, &sql, &[task.0])
}

/// What was said to `task` itself, and how far each word came.
pub fn told(conn: &Connection, task: TaskId) -> Result<Vec<Told>> {
    if !has_table(conn, "words")? {
        return Ok(Vec::new());
    }
    let sql = format!("SELECT {COLUMNS} FROM words w WHERE w.task_id = ?1 ORDER BY w.id");
    let words = list(conn, &sql, &[task.0])?;
    words.into_iter().map(|w| how_far(conn, w)).collect()
}

/// `word`, and how far it came.
pub fn told_word(conn: &Connection, word: WordId) -> Result<Option<Told>> {
    if !has_table(conn, "words")? {
        return Ok(None);
    }
    let sql = format!("SELECT {COLUMNS} FROM words w WHERE w.id = ?1");
    let word = list(conn, &sql, &[word.0])?.pop();
    word.map(|w| how_far(conn, w)).transpose()
}

fn how_far(conn: &Connection, word: Word) -> Result<Told> {
    // what the run it goes on from said counts too, as its model saw it
    let mut stmt = conn.prepare_cached(
        "WITH RECURSIVE trunk (of, id) AS (
           SELECT run_id, run_id FROM heard WHERE word = ?1
           UNION SELECT trunk.of, r.retry_of FROM trunk JOIN runs r USING (id)
           WHERE r.retry_of IS NOT NULL)
         SELECT h.run_id, r.task_id, h.at,
           (SELECT count(*) FROM trunk JOIN session_entries e ON e.run_id = trunk.id
            WHERE trunk.of = h.run_id AND e.id < h.entry
              AND json_extract(e.body, '$.role') = 'assistant'),
           h.entry = (SELECT min(e.id) FROM trunk JOIN session_entries e ON e.run_id = trunk.id
                      WHERE trunk.of = h.run_id)
         FROM heard h JOIN runs r ON r.id = h.run_id WHERE h.word = ?1 ORDER BY h.run_id",
    )?;
    let heard = stmt.query_map([word.id.0], |r| {
        Ok(Hearing {
            run: RunId(r.get(0)?),
            task: TaskId(r.get(1)?),
            at: r.get(2)?,
            step: r.get::<_, u32>(3)? + 1,
            briefed: r.get(4)?,
        })
    })?;
    let heard = heard.collect::<rusqlite::Result<Vec<_>>>()?;
    let answered = !heard.is_empty()
        && conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM answered_words WHERE word = ?1)",
            [word.id.0],
            |r| r.get(0),
        )?;
    let passed = conn
        .query_row("SELECT id FROM talk WHERE word = ?1", [word.id.0], |r| {
            r.get(0).map(MessageId)
        })
        .optional()?;
    Ok(Told {
        word,
        heard,
        answered,
        passed,
    })
}

/// What the crew that first heard `word` said and did next.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    /// Its next words; `None` when it said nothing after it.
    pub said: Option<String>,
    /// The scripts it ran after it, oldest first.
    pub did: Vec<ExecutionId>,
}

/// [`Answer`] to `word`; empty when nobody heard it.
pub fn answer_to(conn: &Connection, word: WordId) -> Result<Answer> {
    const AFTER: &str = "WITH RECURSIVE after (run_id, entry) AS (
        SELECT * FROM (SELECT run_id, entry FROM heard WHERE word = ?1 ORDER BY run_id LIMIT 1)
        UNION SELECT r.id, a.entry FROM after a JOIN runs r ON r.retry_of = a.run_id)
      SELECT %s FROM after a
      JOIN session_entries e ON e.run_id = a.run_id AND e.id > a.entry
        AND json_extract(e.body, '$.role') = 'assistant'
      JOIN json_each(e.body, '$.content') c";
    let said = "json_extract(c.value, '$.text')";
    let sql = format!(
        "{} WHERE json_extract(c.value, '$.type') = 'text' AND trim({said}, char(9, 10, 13, 32)) <> ''
         ORDER BY e.id, c.key LIMIT 1",
        AFTER.replace("%s", said)
    );
    let said = conn
        .query_row(&sql, [word.0], |r| r.get::<_, String>(0))
        .optional()?;
    let sql = format!(
        "{} JOIN run_calls x ON x.run_id = a.run_id AND x.call_id = json_extract(c.value, '$.id')
         WHERE json_extract(c.value, '$.type') = 'tool_call' ORDER BY x.execution_id",
        AFTER.replace("%s", "x.execution_id")
    );
    let mut stmt = conn.prepare(&sql)?;
    let did = stmt.query_map([word.0], |r| r.get(0).map(ExecutionId))?;
    Ok(Answer {
        said: said.map(|s| s.trim().to_owned()),
        did: did.collect::<rusqlite::Result<_>>()?,
    })
}

/// The words that `run` has still to hear.
fn waiting(conn: &Connection, run: RunId) -> Result<Vec<Word>> {
    let task: i64 = conn.query_row("SELECT task_id FROM runs WHERE id = ?1", [run.0], |r| {
        r.get(0)
    })?;
    // it heard them in order, so all after the last one wait
    let sql = format!(
        "WITH RECURSIVE {LINE},
           trunk (id) AS (
             SELECT ?2 UNION SELECT r.retry_of FROM trunk JOIN runs r USING (id)
             WHERE r.retry_of IS NOT NULL)
         SELECT {COLUMNS} FROM words w WHERE w.task_id IN line
           AND w.id > coalesce((SELECT max(h.word) FROM trunk JOIN heard h ON h.run_id = trunk.id), 0)
         ORDER BY w.id"
    );
    list(conn, &sql, &[task, run.0])
}

/// Writes a word down that its crew can hear. `card`: the one whose pick sends it.
fn write_word(
    tx: &Connection,
    task: TaskId,
    text: &str,
    pasted: &[String],
    card: Option<OfferId>,
) -> Result<WordId> {
    let mut pasted: Vec<&String> = pasted.iter().filter(|p| stands_in(p, text)).collect();
    pasted.sort_by_key(|p| std::cmp::Reverse(p.len()));
    pasted.dedup();
    tx.execute(
        "INSERT INTO words (task_id, text, pasted, card) VALUES (?1, ?2, ?3, ?4)",
        params![
            task.0,
            text,
            serde_json::to_string(&pasted)?,
            card.map(|c| c.0)
        ],
    )?;
    Ok(WordId(tx.last_insert_rowid()))
}

/// `run` heard `words` at `entry` of its transcript.
fn hear(
    tx: &Connection,
    run: RunId,
    entry: Option<i64>,
    words: impl Iterator<Item = WordId>,
) -> Result<()> {
    for word in words {
        tx.execute(
            "INSERT INTO heard (word, run_id, entry) VALUES (?1, ?2, ?3)",
            params![word.0, run.0, entry],
        )?;
    }
    Ok(())
}

impl Ledger {
    /// Words.tla `Say`: the sovereign says `text` to `task`, `pasted` being the pieces of it that
    /// they pasted. An error says why no crew will hear it.
    pub fn say_to(&self, task: TaskId, text: &str, pasted: &[String]) -> Result<WordId> {
        let text = text.trim();
        let tx = self.write()?;
        self.can_hear(&tx, task, text)?;
        let id = write_word(&tx, task, text, pasted, None)?;
        tx.commit()?;
        Ok(id)
    }

    /// Whether the crew of `task` can be passed `brief` from the talk; an error says why not. It must
    /// tell the crew something that neither its card nor a word from the talk told before.
    pub fn can_pass_on(&self, tells: &Tells) -> Result<()> {
        self.may_pass_on(&self.conn, tells)
    }

    fn may_pass_on(&self, conn: &Connection, tells: &Tells) -> Result<()> {
        self.can_hear(conn, tells.task, &tells.brief.text())?;
        let mut told = vec![agreed(conn, tells.task)?.brief];
        let words = words_to(conn, tells.task)?;
        told.extend(words.into_iter().filter_map(|w| Some(w.sent?.brief)));
        match tells.brief.is_in(&told) {
            true => Err(Error::Invalid("its crew was told this already".into())),
            false => Ok(()),
        }
    }

    /// The word that the pick of `card` sends, in the transaction that records the pick.
    pub(crate) fn say_from_card(
        &self,
        tx: &Connection,
        card: OfferId,
        tells: &Tells,
    ) -> Result<WordId> {
        self.may_pass_on(tx, tells)?;
        let text = tells.brief.text();
        let mut pastes = Vec::new();
        for quote in tells.brief.said.iter().filter(|q| q.pasted) {
            // a piece of the quote, or all of it when it is a piece of what they pasted
            let mut pieces = pasted(tx, quote.message)?;
            pieces.retain(|p| stands_in(p, &quote.words));
            match pieces.is_empty() {
                true => pastes.push(quote.words.clone()),
                false => pastes.extend(pieces),
            }
        }
        write_word(tx, tells.task, text.trim(), &pastes, Some(card))
    }

    /// PassedOn.tla `Offer`: whether call `seq` of `execution`, which belongs to an answer, may put
    /// `tells` on a card; an error says why not. What says nothing new after the cards before it is
    /// offered `again` only when they ask for it.
    pub fn can_offer_to_tell(
        &self,
        execution: ExecutionId,
        seq: Seq,
        tells: &Tells,
        again: bool,
    ) -> Result<()> {
        let no = |why: &str| Err(Error::Invalid(why.into()));
        self.can_pass_on(tells)?;
        let run = self.run_of(execution)?;
        let message = run.map(|r| self.message_of(r)).transpose()?.flatten();
        let mut cards = self.acts_that_tell(tells.task)?;
        // the same call, made once more after a crash
        cards.retain(|c| (c.execution, c.seq) != (execution, seq));
        let Tells { task, brief: new } = tells;
        let shown = |of: &dyn Fn(&ActOffer) -> bool| {
            let cards = cards.iter().filter(|c| of(c));
            let tells = cards
                .flat_map(|c| &c.options)
                .filter_map(|o| o.tells.as_ref());
            // a brief is never empty, so it is not in none
            new.is_in(tells.filter(|t| t.task == *task).map(|t| &t.brief))
        };
        if shown(&|c| Some(c.message) == message.as_ref().map(|m| m.id)) {
            return no("a card of this answer offers that already");
        }
        if !again && shown(&|_| true) {
            return no(
                "a card of yours offered that before, and they did not pick it; only when they ask for it now, offer it with `again: true`",
            );
        }
        Ok(())
    }

    /// Whether the crew of `task` can hear `text`; an error says why not.
    fn can_hear(&self, conn: &Connection, task: TaskId, text: &str) -> Result<()> {
        let no = |why: String| Err(Error::Invalid(why));
        if text.trim().is_empty() {
            return no("nothing was said".into());
        }
        let t = self.task(task)?;
        if !takes_words(conn, task)? {
            return no(match t.status {
                TaskStatus::Active => format!("nobody works on “{}” any more", t.title),
                TaskStatus::Proposed => format!("“{}” has not started", t.title),
                _ => format!("“{}” has ended", t.title),
            });
        }
        let length = text.chars().count();
        if length > MAX_WORD {
            return no(format!(
                "that is {length} characters, and a crew at work hears at most {MAX_WORD} at once"
            ));
        }
        let before: usize = words_to(conn, task)?
            .iter()
            .map(|w| w.text.chars().count())
            .sum();
        if before + length > MAX_WORDS {
            return no(format!(
                "“{}” was told as much as a crew can keep in mind while it works. Stop it, and offer it anew with what holds now",
                t.title
            ));
        }
        Ok(())
    }

    /// [`takes_words`].
    pub fn takes_words(&self, task: TaskId) -> Result<bool> {
        takes_words(&self.conn, task)
    }

    /// [`words_to`].
    pub fn words_to(&self, task: TaskId) -> Result<Vec<Word>> {
        words_to(&self.conn, task)
    }

    /// [`told`].
    pub fn told(&self, task: TaskId) -> Result<Vec<Told>> {
        told(&self.conn, task)
    }

    /// [`told_word`].
    pub fn told_word(&self, word: WordId) -> Result<Option<Told>> {
        told_word(&self.conn, word)
    }

    /// The word that the pick of `card` sent.
    pub fn word_from(&self, card: OfferId) -> Result<Option<WordId>> {
        let sql = "SELECT id FROM words WHERE card = ?1";
        let word = self.conn.query_row(sql, [card.0], |r| r.get(0).map(WordId));
        Ok(word.optional()?)
    }

    /// [`answer_to`].
    pub fn answer_to(&self, word: WordId) -> Result<Answer> {
        answer_to(&self.conn, word)
    }

    /// Words.tla `Begin`: appends the first entry of a run's transcript, a briefing that tells the
    /// words `told`.
    pub fn append_briefing(&self, run: RunId, briefing: &Value, told: &[WordId]) -> Result<()> {
        let tx = self.write()?;
        let entry = append(&tx, run, &[(EntryKind::Message, briefing.clone())])?;
        hear(&tx, run, entry, told.iter().copied())?;
        tx.commit()?;
        Ok(())
    }

    /// Words.tla `Request` and `Report`: appends `entries` to a run's transcript and, in the same
    /// commit, what the run has not heard yet, in the message that `say` makes of it. Only when
    /// nothing waits, `end` follows instead. Returns what it heard.
    pub fn append_session_heard(
        &self,
        run: RunId,
        entries: &[(EntryKind, Value)],
        end: Option<Value>,
        say: impl FnOnce(&[Word]) -> Value,
    ) -> Result<Option<Value>> {
        let quiet = entries.is_empty() && end.is_none();
        if quiet && waiting(&self.conn, run)?.is_empty() {
            return Ok(None);
        }
        let tx = self.write()?;
        let words = waiting(&tx, run)?;
        let mut all = entries.to_vec();
        let message = (!words.is_empty()).then(|| say(&words));
        match &message {
            Some(m) => all.push((EntryKind::Message, m.clone())),
            None => all.extend(end.map(|e| (EntryKind::End, e))),
        }
        let last = append(&tx, run, &all)?;
        hear(&tx, run, last, words.iter().map(|w| w.id))?;
        tx.commit()?;
        Ok(message)
    }
}
