//! What work changed, for people to read: a few rows under its result, and a page with the lines.
//! Only what the ledger recorded is told as the work's own. Files that changed while its commands
//! ran are named, and it is said that nobody saw who did it (`spec/Changes.tla`).

use std::collections::HashMap;
use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension};
use theseus_canon::{DiffLine, diff, tally};
use theseus_ledger::{
    Changes, FileChange, LeftOut, Look, Rewrite, TaskId, changes_of, content_hash, files, revealed,
};

use theseus_lang::{Lang, Phrase};

use crate::Reply;
use crate::app::Tui;
use crate::reader::has_table;
use crate::sheet::Page;
use crate::talk::{Conversation, What};

/// Most files named under a result.
const FILES: usize = 5;
/// Most lines of one file on the page.
const LINES: usize = 1_000;
/// Longest name list in a sentence.
const NAMES: usize = 3;

/// What stands under a result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Brief {
    /// A file, and how much of it changed.
    pub files: Vec<(String, Phrase)>,
    /// Sentences: the files not named above, and what nobody saw.
    pub more: Vec<Phrase>,
}

/// The briefs of the work that ended in the talk.
#[derive(Clone, Default)]
pub(crate) struct Changed(HashMap<TaskId, (i64, Option<Brief>)>);

impl Changed {
    /// `None`: it changed nothing that is known.
    pub fn of(&self, task: TaskId) -> Option<&Brief> {
        self.0.get(&task)?.1.as_ref()
    }

    /// Reads what is new on record about the work in `talk`.
    pub fn read(&mut self, conn: &Connection, talk: &Conversation) {
        let ended = talk.lines.iter().filter_map(|l| match &l.what {
            What::Ended { task, .. } => Some(*task),
            _ => None,
        });
        let mut now = HashMap::new();
        for task in ended {
            let mark = mark(conn, task).unwrap_or(0);
            let known = self.0.remove(&task).filter(|(m, _)| *m == mark);
            let brief = known.unwrap_or_else(|| {
                let brief = (mark > 0).then(|| changes_of(conn, task).ok()).flatten();
                (mark, brief.filter(|c| !c.is_empty()).map(|c| in_brief(&c)))
            });
            now.insert(task, brief);
        }
        self.0 = now;
    }
}

/// What stands under the result of `task`, read now.
pub(crate) fn brief(conn: &Connection, task: TaskId) -> Option<Brief> {
    let changes = changes_of(conn, task).ok()?;
    (!changes.is_empty()).then(|| in_brief(&changes))
}

/// Grows with what is on record about the files of `task` and its parts.
pub(crate) fn mark(conn: &Connection, task: TaskId) -> rusqlite::Result<i64> {
    if !has_table(conn, "file_changes")? {
        return Ok(0);
    }
    conn.query_row(
        "WITH RECURSIVE part (id) AS (
           SELECT ?1 UNION SELECT t.id FROM tasks t JOIN part p ON t.parent = p.id),
         done (id) AS (SELECT c.execution_id FROM run_calls c JOIN runs r ON r.id = c.run_id
           WHERE r.task_id IN (SELECT id FROM part))
         SELECT (SELECT count(*) FROM file_changes WHERE execution_id IN (SELECT id FROM done))
              + (SELECT count(*) FROM command_looks WHERE execution_id IN (SELECT id FROM done))",
        [task.0],
        |r| r.get(0),
    )
}

fn why_left_out(why: LeftOut, lang: Lang) -> &'static str {
    match why {
        LeftOut::Secret => lang.changes.secret,
        LeftOut::Binary => lang.changes.not_text,
        LeftOut::Big => lang.changes.too_long,
        LeftOut::Unread => lang.changes.unread,
    }
}

/// What a rewrite says as lines. The second: whether it is only in what lines hide.
fn lines(r: &Rewrite) -> (Vec<DiffLine<'_>>, bool) {
    let was = r.was.as_deref().unwrap_or_default();
    let lines = diff(was, &r.became);
    let hidden = lines.is_empty() && was != r.became;
    (lines, hidden)
}

/// How much of a file changed, in a few words.
fn note(f: &FileChange) -> Phrase {
    let (mut come, mut go) = (0, 0);
    let mut hidden = false;
    for r in f.rewrites.iter().filter(|_| f.left_out.is_none()) {
        let (lines, only) = lines(r);
        let (c, g) = tally(&lines);
        (come, go) = (come + c, go + g);
        hidden |= only;
    }
    Phrase::with(|lang| noted(f, (come, go), hidden, lang))
}

fn noted(f: &FileChange, (come, go): (usize, usize), hidden: bool, lang: Lang) -> String {
    let mut out = Vec::new();
    if f.new {
        out.push(lang.changes.new.to_owned());
    }
    if let Some(why) = f.left_out {
        out.push(why_left_out(why, lang).to_owned());
        return out.join(" · ");
    }
    if come + go > 0 {
        out.insert(0, format!("+{come} -{go}"));
    } else if hidden && !f.new {
        out.push(lang.changes.line_ends.to_owned());
    } else if f.new {
        out.push(lang.changes.empty.to_owned());
    }
    if f.rewrites.iter().any(|r| r.unsure) {
        out.push(lang.changes.cut_off.to_owned());
    }
    out.join(" · ")
}

/// A file, and how much of it changed.
pub(crate) fn named(f: &FileChange) -> (String, Phrase) {
    (f.path.clone(), note(f))
}

/// Every name there is, a deleted file marked.
fn marked(look: &Look, lang: Lang) -> impl Iterator<Item = String> {
    look.named().map(move |(name, gone)| match gone {
        true => lang.changes.deleted(&revealed(name)),
        false => revealed(name),
    })
}

fn names(look: &Look, lang: Lang) -> String {
    let some: Vec<String> = marked(look, lang).take(NAMES).collect();
    match look.count() - some.len() {
        0 => some.join(", "),
        n => lang.changes.names_more(&some.join(", "), n),
    }
}

fn in_brief(c: &Changes) -> Brief {
    let mut files: Vec<(String, Phrase)> = c
        .files
        .iter()
        .map(|f| (revealed(&f.path), note(f)))
        .collect();
    let mut more = Vec::new();
    // a last one alone is named as well
    if files.len() > FILES + 1 {
        let rest = files.split_off(FILES).len();
        more.push(Phrase::of(|l| l.changes.more_files(rest)));
    }
    let n = c.meanwhile.count();
    if n > 0 {
        more.push(Phrase::with(|lang| {
            lang.changes.meanwhile(n, &names(&c.meanwhile, lang))
        }));
    }
    Brief { files, more }
}

/// A row of the page: a line of a file with its sign, or something said about it.
pub(crate) enum Part {
    Line(char, String),
    Said(Phrase),
}

pub(crate) struct SeenFile {
    pub path: String,
    pub note: Phrase,
    pub parts: Vec<Part>,
}

/// The page of what work changed.
#[derive(Default)]
pub(crate) struct Seen {
    pub files: Vec<SeenFile>,
    /// What nobody saw: a head, what is to be said of it, and names.
    pub unseen: Vec<(Phrase, Phrase, Vec<Phrase>)>,
}

/// How the file stands in the folder now, when it is not as the work left it.
fn since(f: &FileChange, folder: Option<&PathBuf>) -> Option<Phrase> {
    let (last, folder) = (f.last.as_ref()?, folder?);
    let path = folder.join(&f.path);
    match std::fs::metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Some(Phrase::of(|l| l.changes.not_there))
        }
        Ok(m) if m.is_file() && m.len() < 16 << 20 => {
            let now = files::read(&path).ok()?;
            let again = content_hash(&now) != *last;
            again.then(|| Phrase::of(|l| l.changes.changed_since))
        }
        _ => None,
    }
}

fn page(c: &Changes, folder: Option<&PathBuf>) -> Seen {
    let mut out = Seen::default();
    for f in &c.files {
        let mut parts = Vec::new();
        for (i, r) in f.rewrites.iter().enumerate() {
            if i > 0 {
                parts.push(Part::Said(Phrase::of(|l| l.changes.else_changed)));
            }
            let (lines, _) = lines(r);
            for line in lines.iter().take(LINES) {
                parts.push(match line {
                    DiffLine::Same(l) => Part::Line(' ', revealed(l)),
                    DiffLine::New(l) => Part::Line('+', revealed(l)),
                    DiffLine::Gone(l) => Part::Line('-', revealed(l)),
                    DiffLine::Skip(n) => Part::Said(Phrase::of(|l| l.changes.as_it_was(*n))),
                });
            }
            if lines.len() > LINES {
                let rest = lines.len() - LINES;
                parts.push(Part::Said(Phrase::of(|l| l.changes.lines_left(rest))));
            }
        }
        parts.extend(since(f, folder).map(Part::Said));
        out.files.push(SeenFile {
            path: revealed(&f.path),
            note: note(f),
            parts,
        });
    }
    let look = &c.meanwhile;
    if !look.is_empty() {
        let text = Phrase::of(|l| match look.more {
            0 => l.changes.nobody_saw.to_owned(),
            n => l.changes.unnamed(n, &l.changes.nobody_saw),
        });
        // a name reads the same in every language, and what is said of it does not
        let each = Lang::ALL.map(|lang| marked(look, lang).collect::<Vec<_>>());
        let names = 0..each[0].len();
        let names = names.map(|i| Phrase::with(|l| each[l as usize][i].clone()));
        let head = Phrase::of(|l| l.changes.head_meanwhile);
        out.unseen.push((head, text, names.collect()));
    }
    let gaps = Phrase::with(|lang| {
        let gaps = [
            look.cut.then(|| lang.changes.not_whole.to_owned()),
            (c.unlooked > 0).then(|| lang.changes.unlooked(c.unlooked)),
            (c.unmissed > 0).then(|| lang.changes.unmissed(c.unmissed)),
            (c.unkept > 0).then(|| lang.changes.unkept(c.unkept)),
        ];
        gaps.into_iter().flatten().collect::<Vec<_>>().join(" ")
    });
    if !gaps.is_empty() {
        let head = Phrase::of(|l| l.changes.head_untold);
        out.unseen.push((head, gaps, Vec::new()));
    }
    out
}

/// The folder the work was in.
fn folder(conn: &Connection, task: TaskId) -> Option<PathBuf> {
    let dir: Option<Option<String>> = conn
        .query_row(
            "SELECT dir FROM runs WHERE task_id = ?1 ORDER BY id DESC LIMIT 1",
            [task.0],
            |r| r.get(0),
        )
        .optional()
        .ok()?;
    dir.flatten().map(PathBuf::from).filter(|d| d.is_dir())
}

impl Tui {
    /// `/changes task/N`; alone, of the work that ended last in the talk.
    pub(crate) fn open_changes(&mut self, arg: &str) -> Reply {
        self.refresh();
        let task = if arg.is_empty() {
            let last = self
                .snap
                .talk
                .lines
                .iter()
                .rev()
                .find_map(|l| match l.what {
                    What::Ended { task, .. } => Some(task),
                    _ => None,
                });
            last.ok_or_else(|| Phrase::of(|l| l.changes.none_ended))?
        } else {
            let id = arg.strip_prefix("task/").and_then(|n| n.parse().ok());
            let task = TaskId(id.ok_or_else(|| Phrase::of(|l| l.changes.not_work(&arg)))?);
            if self.snap.task(task).is_none() || self.snap.talks.contains(&task) {
                return Err(Phrase::of(|l| l.changes.no_such_work(&task)));
            }
            task
        };
        let Some(page) = self.changes_page(task)? else {
            return Ok(Phrase::of(|l| l.changes.nothing));
        };
        self.close_pages();
        self.show_task(task)?;
        self.open_page(page);
        Ok(Phrase::default())
    }

    /// The page of what `task` changed. `None`: nothing is on record.
    pub(crate) fn changes_page(&mut self, task: TaskId) -> Result<Option<Page>, Phrase> {
        let seen = self.read_now(move |conn| {
            let conn = conn.ok_or_else(|| Phrase::of(|l| l.changes.nothing_on_record))?;
            let changes = changes_of(conn, task).map_err(|e| Phrase::from(e.to_string()))?;
            Ok::<_, Phrase>(page(&changes, folder(conn, task).as_ref()))
        });
        let seen = seen.ok_or_else(|| Phrase::of(|l| l.changes.unreadable))??;
        let empty = seen.files.is_empty() && seen.unseen.is_empty();
        Ok((!empty).then_some(Page::Changes { task, seen }))
    }
}
