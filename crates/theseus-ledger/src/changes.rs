//! What work changed (`spec/Changes.tla`): the files its calls wrote, line by line, and the files
//! that changed while its commands ran, by whom nobody saw.

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};

use crate::proposals::has_table;
use crate::{Error, ExecutionId, Ledger, Result, Seq, TaskId, content_hash};

/// Why the lines of a file are not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeftOut {
    /// It may hold secrets.
    Secret,
    /// It is no text.
    Binary,
    Big,
    /// What it held could not be read.
    Unread,
}

impl LeftOut {
    fn as_str(self) -> &'static str {
        match self {
            LeftOut::Secret => "secret",
            LeftOut::Binary => "binary",
            LeftOut::Big => "big",
            LeftOut::Unread => "unread",
        }
    }
}

/// What a call is about to do to a file.
pub struct NewChange<'a> {
    /// From the folder the work is in, or whole for a file outside it.
    pub path: &'a str,
    /// There is no such file yet.
    pub new: bool,
    /// What it holds now, as far as it was read.
    pub was: Option<&'a [u8]>,
    pub becomes: &'a str,
    pub left_out: Option<LeftOut>,
}

/// The files that changed, or went, while a command ran.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    pub files: Vec<String>,
    /// Those that were there before it and not after.
    pub gone: Vec<String>,
    /// How many more there were.
    pub more: usize,
    /// The folder was not looked over whole.
    pub cut: bool,
}

impl Look {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.gone.is_empty()
    }

    /// How many files, those not named included.
    pub fn count(&self) -> usize {
        self.files.len() + self.gone.len() + self.more
    }

    /// Each name, and whether the file was deleted: those first, for nothing else tells of them.
    pub fn named(&self) -> impl Iterator<Item = (&str, bool)> {
        let gone = self.gone.iter().map(|n| (&**n, true));
        gone.chain(self.files.iter().map(|n| (&**n, false)))
    }
}

/// What stood in a file, and what the work made of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rewrite {
    /// `None`: there was no such file.
    pub was: Option<String>,
    pub became: String,
    /// The call was cut off, so it may not have been written.
    pub unsure: bool,
}

/// One file the work wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    /// There was no such file before.
    pub new: bool,
    /// In order. More than one: something else changed the file in between.
    pub rewrites: Vec<Rewrite>,
    /// Why there is no more to tell than that it was written.
    pub left_out: Option<LeftOut>,
    /// The hash of what the work left there; `None` where that is not known.
    pub last: Option<String>,
}

/// What a Task and its parts changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub files: Vec<FileChange>,
    /// Files that changed while its commands ran: by them, by other work or by a person.
    pub meanwhile: Look,
    /// Commands after which nobody looked: they were cut off, or ran before looks were kept.
    pub unlooked: usize,
    /// Commands after which nobody looked for deleted files: looks from before that was done.
    pub unmissed: usize,
    /// Writes from before their lines were kept.
    pub unkept: usize,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.meanwhile.is_empty()
    }
}

impl Ledger {
    /// Changes.tla `ChangeRecord`: before the call writes. When it runs again after a crash and the
    /// file holds already what it writes, the first record stands.
    pub fn record_change(&self, id: ExecutionId, seq: Seq, c: &NewChange<'_>) -> Result<()> {
        let tx = self.write()?;
        let again: Option<i64> = tx
            .query_row(
                "SELECT id FROM file_changes WHERE execution_id = ?1 AND seq = ?2",
                params![id.0, seq],
                |r| r.get(0),
            )
            .optional()?;
        if again.is_some() && c.was == Some(c.becomes.as_bytes()) {
            return Ok(());
        }
        let keep = |text: &str| -> Result<String> {
            let hash = content_hash(text.as_bytes());
            tx.execute(
                "INSERT OR IGNORE INTO texts (hash, text) VALUES (?1, ?2)",
                params![hash, text],
            )?;
            Ok(hash)
        };
        let was = c.was.map(std::str::from_utf8);
        let left_out = match was {
            Some(Err(_)) => c.left_out.or(Some(LeftOut::Binary)),
            None if !c.new => c.left_out.or(Some(LeftOut::Unread)),
            _ => c.left_out,
        };
        let (was, became) = match (left_out, was) {
            (None, Some(Ok(was))) => (Some(keep(was)?), Some(keep(c.becomes)?)),
            (None, _) => (None, Some(keep(c.becomes)?)),
            _ => (None, None),
        };
        let hash = match left_out {
            Some(LeftOut::Secret) => None,
            _ => Some(content_hash(c.becomes.as_bytes())),
        };
        tx.execute(
            "INSERT INTO file_changes (execution_id, seq, path, new, was, became, became_hash, left_out)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (execution_id, seq) DO UPDATE SET path = excluded.path, new = excluded.new,
               was = excluded.was, became = excluded.became, became_hash = excluded.became_hash,
               left_out = excluded.left_out",
            params![
                id.0,
                seq,
                c.path,
                c.new,
                was,
                became,
                hash,
                left_out.map(LeftOut::as_str)
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The hash of what the last recorded call put in the file at `path`, whoever's call it was.
    pub fn last_put(&self, path: &str) -> Result<Option<String>> {
        let last: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT became_hash FROM file_changes WHERE path = ?1 ORDER BY id DESC LIMIT 1",
                [path],
                |r| r.get(0),
            )
            .optional()?;
        Ok(last.flatten())
    }

    /// This ledger's file. `None`: it is in memory only.
    pub fn path(&self) -> Option<&std::path::Path> {
        let path = self.conn.path().filter(|p| !p.is_empty());
        path.map(std::path::Path::new)
    }

    /// Whether `path` is this ledger's own file, or one SQLite keeps beside it.
    pub fn is_own_file(&self, path: &std::path::Path) -> bool {
        let Some(own) = self.path() else {
            return false;
        };
        let name = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
        let (Some(it), Some(db)) = (name(path), name(own)) else {
            return false;
        };
        let beside = ["", "-wal", "-shm", "-journal"];
        beside.iter().any(|end| it.strip_prefix(&db) == Some(end))
            && path.with_file_name(&db).canonicalize().ok() == own.canonicalize().ok()
    }

    /// Whether a call wrote the file at `path` since `since`, in milliseconds since 1970.
    pub fn put_since(&self, path: &str, since: i64) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM file_changes
             WHERE path = ?1 AND unixepoch(at, 'subsec') * 1000 >= ?2)",
            params![path, since],
            |r| r.get(0),
        )?)
    }

    /// Changes.tla `CommandBack`. A command that ran again after a crash adds to what was seen.
    pub fn record_look(&self, id: ExecutionId, seq: Seq, look: &Look) -> Result<()> {
        let tx = self.write()?;
        let earlier: Option<(String, Option<String>, usize, bool)> = tx
            .query_row(
                "SELECT files, gone, more, cut FROM command_looks WHERE execution_id = ?1 AND seq = ?2",
                params![id.0, seq],
                |r| {
                    let more = r.get::<_, i64>(2)?.max(0) as usize;
                    Ok((r.get(0)?, r.get(1)?, more, r.get(3)?))
                },
            )
            .optional()?;
        let mut all = Seen::default();
        let (mut more, mut cut) = (look.more, look.cut);
        if let Some((files, gone, n, c)) = earlier {
            all.add(names(&files)?, names(gone.as_deref().unwrap_or("[]"))?);
            (more, cut) = (more.max(n), cut || c);
        }
        all.add(look.files.clone(), look.gone.clone());
        tx.execute(
            "INSERT INTO command_looks (execution_id, seq, files, gone, more, cut)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (execution_id, seq) DO UPDATE SET files = excluded.files,
               gone = excluded.gone, more = excluded.more, cut = excluded.cut",
            params![
                id.0,
                seq,
                serde_json::to_string(&all.files)?,
                serde_json::to_string(&all.gone)?,
                more as i64,
                cut
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// What `task` and its parts changed.
    pub fn changes_of(&self, task: TaskId) -> Result<Changes> {
        changes_of(&self.conn, task)
    }
}

fn names(json: &str) -> Result<Vec<String>> {
    serde_json::from_str(json).map_err(Error::from)
}

/// The looks after several commands, as one: how the last of them found a file counts.
#[derive(Default)]
struct Seen {
    files: BTreeSet<String>,
    gone: BTreeSet<String>,
}

impl Seen {
    fn add(&mut self, files: Vec<String>, gone: Vec<String>) {
        for name in files {
            self.gone.remove(&name);
            self.files.insert(name);
        }
        for name in gone {
            self.files.remove(&name);
            self.gone.insert(name);
        }
    }
}

/// The executions of a Task and of the parts it was split into.
const EXECUTIONS: &str = "WITH RECURSIVE part (id) AS (
      SELECT ?1 UNION SELECT t.id FROM tasks t JOIN part p ON t.parent = p.id),
    done (id) AS (SELECT c.execution_id FROM run_calls c JOIN runs r ON r.id = c.run_id
      WHERE r.task_id IN (SELECT id FROM part))";

/// One execution alone.
const ALONE: &str = "WITH done (id) AS (SELECT ?1)";

/// One recorded call, as the journal says it went.
struct Step {
    path: String,
    new: bool,
    was: Option<String>,
    became: Option<String>,
    hash: Option<String>,
    left_out: Option<LeftOut>,
    sure: bool,
}

/// [`Ledger::changes_of`], for a reader of its own. On an older ledger nothing was kept, and only
/// how many calls there were is told.
pub fn changes_of(conn: &Connection, task: TaskId) -> Result<Changes> {
    changes(conn, EXECUTIONS, task.0)
}

/// What one execution changed.
pub fn changes_in(conn: &Connection, id: ExecutionId) -> Result<Changes> {
    changes(conn, ALONE, id.0)
}

fn changes(conn: &Connection, those: &str, of: i64) -> Result<Changes> {
    let mut out = Changes::default();
    let kept = has_table(conn, "file_changes")?;
    let count = |sql: &str| -> Result<usize> {
        let n: i64 = conn.query_row(&format!("{those} {sql}"), [of], |r| r.get(0))?;
        Ok(n.max(0) as usize)
    };
    let without = |table: &str| match kept {
        true => format!(
            "AND NOT EXISTS (SELECT 1 FROM {table} x WHERE x.execution_id = j.execution_id AND x.seq = j.seq)"
        ),
        false => String::new(),
    };
    out.unkept = count(&format!(
        "SELECT count(*) FROM journal j WHERE execution_id IN (SELECT id FROM done)
           AND fn IN ('fs.write', 'fs.edit') AND state = 'done'
           AND json_type(result, '$.err') IS NULL {}",
        without("file_changes")
    ))?;
    out.unlooked = count(&format!(
        "SELECT count(*) FROM journal j WHERE execution_id IN (SELECT id FROM done) AND fn = 'sh'
           AND coalesce(json_extract(result, '$.err.name'), '')
             NOT IN ('NotGranted', 'Denied', 'IoError', 'TypeError') {}",
        without("command_looks")
    ))?;
    if !kept {
        return Ok(out);
    }
    let mut stmt = conn.prepare(&format!(
        "{those} SELECT c.path, c.new, a.text, b.text, c.became_hash, c.left_out, j.state = 'done',
           json_extract(j.result, '$.err.name')
         FROM file_changes c JOIN journal j ON j.execution_id = c.execution_id AND j.seq = c.seq
         LEFT JOIN texts a ON a.hash = c.was LEFT JOIN texts b ON b.hash = c.became
         WHERE c.execution_id IN (SELECT id FROM done) ORDER BY c.id"
    ))?;
    let rows = stmt.query_map([of], |r| {
        let left_out: Option<String> = r.get(5)?;
        let step = Step {
            path: r.get(0)?,
            new: r.get(1)?,
            was: r.get(2)?,
            became: r.get(3)?,
            hash: r.get(4)?,
            left_out: left_out.map(|why| match why.as_str() {
                "secret" => LeftOut::Secret,
                "binary" => LeftOut::Binary,
                "unread" => LeftOut::Unread,
                _ => LeftOut::Big,
            }),
            sure: true,
        };
        Ok((step, r.get::<_, bool>(6)?, r.get::<_, Option<String>>(7)?))
    })?;
    let mut files: Vec<(String, Vec<Step>)> = Vec::new();
    for row in rows {
        let (mut step, done, error) = row?;
        match error.as_deref() {
            None => step.sure = done,
            Some("Interrupted") => step.sure = false,
            // it failed, and nothing was written
            Some(_) => continue,
        }
        match files.iter_mut().find(|(path, _)| *path == step.path) {
            Some((_, steps)) => steps.push(step),
            None => files.push((step.path.clone(), vec![step])),
        }
    }
    out.files = files
        .into_iter()
        .filter_map(|(path, steps)| told(path, steps))
        .collect();
    out.files.sort_by(|a, b| a.path.cmp(&b.path));

    let looks_for_gone: bool = conn.query_row(
        "SELECT count(*) > 0 FROM pragma_table_info('command_looks') WHERE name = 'gone'",
        [],
        |r| r.get(0),
    )?;
    let gone = if looks_for_gone { "gone" } else { "NULL" };
    let mut stmt = conn.prepare(&format!(
        "{those} SELECT files, {gone}, more, cut FROM command_looks
         WHERE execution_id IN (SELECT id FROM done) ORDER BY execution_id, seq"
    ))?;
    let rows = stmt.query_map([of], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, bool>(3)?,
        ))
    })?;
    let mut all = Seen::default();
    for row in rows {
        let (files, gone, more, cut) = row?;
        out.unmissed += usize::from(gone.is_none());
        all.add(names(&files)?, names(gone.as_deref().unwrap_or("[]"))?);
        out.meanwhile.more = out.meanwhile.more.max(more.max(0) as usize);
        out.meanwhile.cut |= cut;
    }
    out.meanwhile.files = all.files.into_iter().collect();
    out.meanwhile.gone = all.gone.into_iter().collect();
    Ok(out)
}

/// The calls that wrote one file, as what the work did to it. `None`: in the end, nothing.
fn told(path: String, steps: Vec<Step>) -> Option<FileChange> {
    let first = steps.first()?;
    let (new, left_out) = (first.new, steps.iter().find_map(|s| s.left_out));
    let mut last = steps.last().and_then(|s| s.hash.clone());
    let mut rewrites: Vec<Rewrite> = Vec::new();
    if left_out.is_none() {
        let mut steps = steps.into_iter().peekable();
        while let Some(s) = steps.next() {
            let Some(became) = s.became else { continue };
            let mut unsure = !s.sure;
            if unsure && let Some(next) = steps.peek() {
                // what the next call found there tells whether this one had come to pass
                if next.was == s.was {
                    continue;
                }
                unsure = next.was.as_ref() != Some(&became);
            }
            match rewrites.last_mut() {
                Some(r) if !unsure && !r.unsure && s.was.as_ref() == Some(&r.became) => {
                    r.became = became;
                }
                _ => rewrites.push(Rewrite {
                    was: s.was,
                    became,
                    unsure,
                }),
            }
        }
        if rewrites.last().is_none_or(|r| r.unsure) {
            last = None;
        }
        rewrites.retain(|r| r.was.as_ref() != Some(&r.became));
        if rewrites.is_empty() {
            return None;
        }
    }
    Some(FileChange {
        path,
        new,
        rewrites,
        left_out,
        last,
    })
}
