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
    pub files: Vec<(String, String)>,
    /// Sentences: the files not named above, and what nobody saw.
    pub more: Vec<String>,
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

fn plural(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

fn why_left_out(why: LeftOut) -> &'static str {
    match why {
        LeftOut::Secret => "not shown, it may hold secrets",
        LeftOut::Binary => "not text",
        LeftOut::Big => "too long to show",
        LeftOut::Unread => "what it held before could not be read",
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
fn note(f: &FileChange) -> String {
    let mut out = Vec::new();
    if f.new {
        out.push("new".to_owned());
    }
    if let Some(why) = f.left_out {
        out.push(why_left_out(why).to_owned());
        return out.join(" · ");
    }
    let (mut come, mut go) = (0, 0);
    let mut hidden = false;
    for r in &f.rewrites {
        let (lines, only) = lines(r);
        let (c, g) = tally(&lines);
        (come, go) = (come + c, go + g);
        hidden |= only;
    }
    if come + go > 0 {
        out.insert(0, format!("+{come} -{go}"));
    } else if hidden && !f.new {
        out.push("only how its lines end".to_owned());
    } else if f.new {
        out.push("empty".to_owned());
    }
    if f.rewrites.iter().any(|r| r.unsure) {
        out.push("cut off while writing, so it may not be there".to_owned());
    }
    out.join(" · ")
}

/// A file, and how much of it changed.
pub(crate) fn named(f: &FileChange) -> (String, String) {
    (f.path.clone(), note(f))
}

/// Every name there is, a deleted file marked.
fn marked(look: &Look) -> impl Iterator<Item = String> {
    look.named().map(|(name, gone)| match gone {
        true => format!("{} (deleted)", revealed(name)),
        false => revealed(name),
    })
}

fn names(look: &Look) -> String {
    let some: Vec<String> = marked(look).take(NAMES).collect();
    match look.count() - some.len() {
        0 => some.join(", "),
        n => format!("{} and {n} more", some.join(", ")),
    }
}

fn in_brief(c: &Changes) -> Brief {
    let mut files: Vec<(String, String)> = c
        .files
        .iter()
        .map(|f| (revealed(&f.path), note(f)))
        .collect();
    let mut more = Vec::new();
    // a last one alone is named as well
    if files.len() > FILES + 1 {
        let rest = files.split_off(FILES).len();
        more.push(format!("and {}", plural(rest, "more file", "more files")));
    }
    let n = c.meanwhile.count();
    if n > 0 {
        more.push(format!(
            "{} changed while its commands ran, by them or by something else: {}",
            plural(n, "file", "files"),
            names(&c.meanwhile)
        ));
    }
    Brief { files, more }
}

/// A row of the page: a line of a file with its sign, or something said about it.
pub(crate) enum Part {
    Line(char, String),
    Said(String),
}

pub(crate) struct SeenFile {
    pub path: String,
    pub note: String,
    pub parts: Vec<Part>,
}

/// The page of what work changed.
#[derive(Default)]
pub(crate) struct Seen {
    pub files: Vec<SeenFile>,
    /// What nobody saw: a head, what is to be said of it, and names.
    pub unseen: Vec<(String, String, Vec<String>)>,
}

/// How the file stands in the folder now, when it is not as the work left it.
fn since(f: &FileChange, folder: Option<&PathBuf>) -> Option<&'static str> {
    let (last, folder) = (f.last.as_ref()?, folder?);
    let path = folder.join(&f.path);
    match std::fs::metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some("It is not there any more."),
        Ok(m) if m.is_file() && m.len() < 16 << 20 => {
            let now = files::read(&path).ok()?;
            (content_hash(&now) != *last).then_some("It was changed again since.")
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
                let line = "Something else changed it here. Then the work went on:";
                parts.push(Part::Said(line.into()));
            }
            let (lines, _) = lines(r);
            for line in lines.iter().take(LINES) {
                parts.push(match line {
                    DiffLine::Same(l) => Part::Line(' ', revealed(l)),
                    DiffLine::New(l) => Part::Line('+', revealed(l)),
                    DiffLine::Gone(l) => Part::Line('-', revealed(l)),
                    DiffLine::Skip(n) => {
                        let n = plural(*n, "line as it was", "lines as they were");
                        Part::Said(format!("⋯ {n}"))
                    }
                });
            }
            if lines.len() > LINES {
                let rest = plural(lines.len() - LINES, "more line", "more lines");
                parts.push(Part::Said(format!("⋯ {rest}, not shown here")));
            }
        }
        parts.extend(since(f, folder).map(|text| Part::Said(text.into())));
        out.files.push(SeenFile {
            path: revealed(&f.path),
            note: note(f),
            parts,
        });
    }
    let look = &c.meanwhile;
    if !look.is_empty() {
        let mut text = "Its commands may have done it, or other work, or you: nobody saw who, so \
                        no lines are shown. Files that git is told to leave out are not looked at."
            .to_owned();
        if look.more > 0 {
            let more = plural(look.more, "more file is", "more files are");
            text = format!("{more} not named. {text}");
        }
        let head = "Changed while its commands ran".to_owned();
        out.unseen.push((head, text, marked(look).collect()));
    }
    let mut gaps = Vec::new();
    if look.cut {
        gaps.push("The folder is large and was not looked over whole after a command.".to_owned());
    }
    if c.unlooked > 0 {
        let n = plural(c.unlooked, "command", "commands");
        gaps.push(format!("Nobody looked at what {n} changed."));
    }
    if c.unmissed > 0 {
        let n = plural(c.unmissed, "command", "commands");
        gaps.push(format!("Whether {n} deleted files is not on record."));
    }
    if c.unkept > 0 {
        let n = plural(c.unkept, "write to a file is", "writes to files are");
        gaps.push(format!("{n} on record without the lines."));
    }
    if !gaps.is_empty() {
        let head = "What cannot be told".to_owned();
        out.unseen.push((head, gaps.join(" "), Vec::new()));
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

/// What is said where there is no such page.
pub(crate) const NOTHING: &str = "No change to a file is on record for it. Files that git is told to \
                                  leave out are not looked at.";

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
            last.ok_or("no work has ended in this talk yet; name one, such as /changes task/4")?
        } else {
            let id = arg.strip_prefix("task/").and_then(|n| n.parse().ok());
            let task = TaskId(id.ok_or_else(|| format!("{arg} is not work, such as task/4"))?);
            if self.snap.task(task).is_none() || self.snap.talks.contains(&task) {
                return Err(format!("there is no work called {task}"));
            }
            task
        };
        let Some(page) = self.changes_page(task)? else {
            return Ok(NOTHING.into());
        };
        self.close_pages();
        self.show_task(task)?;
        self.open_page(page);
        Ok(String::new())
    }

    /// The page of what `task` changed. `None`: nothing is on record.
    pub(crate) fn changes_page(&mut self, task: TaskId) -> Result<Option<Page>, String> {
        let seen = self.read_now(move |conn| {
            let conn = conn.ok_or("nothing is on record yet")?;
            let changes = changes_of(conn, task).map_err(|e| e.to_string())?;
            Ok::<_, String>(page(&changes, folder(conn, task).as_ref()))
        });
        let seen = seen.ok_or("it could not be read")??;
        let empty = seen.files.is_empty() && seen.unseen.is_empty();
        Ok((!empty).then_some(Page::Changes { task, seen }))
    }
}
