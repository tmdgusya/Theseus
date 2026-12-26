//! The talk that a piece of work came from, to be read: it opens where the work was offered, and
//! what is further up or down is read when somebody goes there. It lies over the page or the view
//! it was opened on, so Esc goes back to that. Drawn in `ui/behind.rs`.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use rusqlite::{Connection, OptionalExtension, params};
use theseus_lang::Phrase;
use theseus_ledger::{TaskId, offered_in};

use crate::Reply;
use crate::app::Tui;
use crate::session::settled;
use crate::sheet::{Page, Sheet};
use crate::talk::{self, What};
use crate::ui::chat::Said;

/// How many messages are read at a time, before a place and after it.
const PAGE: usize = 30;

/// Where a piece of work came from: the message in whose answer it was offered.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Origin {
    pub message: i64,
    pub at: String,
    pub text: String,
}

/// `None`: nobody offered it in a talk.
pub(crate) fn origin(conn: &Connection, task: TaskId) -> Option<Origin> {
    // a ledger older than what it takes to tell knows of none
    let message = offered_in(conn, task).ok().flatten()?.0;
    let sql = "SELECT at, coalesce(text, '') FROM talk WHERE id = ?1";
    let read = conn.query_row(sql, [message], |r| {
        Ok(Origin {
            message,
            at: r.get(0)?,
            text: r.get(1)?,
        })
    });
    read.optional().ok().flatten()
}

/// A message with its answer and what was offered in it.
pub(crate) struct Message {
    pub id: i64,
    pub what: What,
    /// Its rows as they were drawn last.
    pub rows: Option<Vec<Said>>,
}

/// A message as it was read.
type Found = (i64, What);

fn fresh((id, what): Found) -> Message {
    Message {
        id,
        what,
        rows: None,
    }
}

/// All it takes to open the page.
struct Opened {
    origin: Origin,
    said: Vec<Found>,
    before: bool,
    after: bool,
}

pub(crate) struct Behind {
    pub task: TaskId,
    pub origin: Origin,
    pub said: Vec<Message>,
    /// There is more in the talk before the first of these, and after the last.
    before: bool,
    after: bool,
    /// What stands on top of the page, as a message and a row of it. `None`: wherever the page was
    /// scrolled to.
    pub top: Option<(i64, usize)>,
    /// The first row of each message, as the last frame laid them out.
    pub starts: Vec<usize>,
    /// What the rows were drawn for: a width, and a palette.
    pub look: u64,
}

/// The messages of the talk of `from` that are after it, or before it, the nearest [`PAGE`], and
/// whether there are more.
fn beside(conn: &Connection, from: i64, after: bool) -> rusqlite::Result<(Vec<Found>, bool)> {
    let (than, order) = if after { (">", "") } else { ("<", "DESC") };
    let mut stmt = conn.prepare(&format!(
        "SELECT id FROM talk WHERE conversation = (SELECT conversation FROM talk WHERE id = ?1)
           AND kind = 'said' AND id {than} ?1 ORDER BY id {order} LIMIT {PAGE}"
    ))?;
    let ids = stmt.query_map(params![from], |r| r.get(0))?;
    let mut ids = ids.collect::<rusqlite::Result<Vec<i64>>>()?;
    let more = ids.len() == PAGE;
    if !after {
        ids.reverse();
    }
    let read = ids.into_iter().map(|id| message(conn, id));
    Ok((read.collect::<rusqlite::Result<_>>()?, more))
}

fn message(conn: &Connection, id: i64) -> rusqlite::Result<Found> {
    Ok((id, talk::message(conn, id)?))
}

impl Opened {
    fn read(conn: &Connection, task: TaskId) -> rusqlite::Result<Option<Opened>> {
        let Some(origin) = origin(conn, task) else {
            return Ok(None);
        };
        let (mut said, before) = beside(conn, origin.message, false)?;
        said.push(message(conn, origin.message)?);
        let (later, after) = beside(conn, origin.message, true)?;
        said.extend(later);
        Ok(Some(Opened {
            origin,
            said,
            before,
            after,
        }))
    }
}

impl Behind {
    fn new(task: TaskId, read: Opened) -> Behind {
        Behind {
            task,
            // its first row is the bare one before what was said
            top: Some((read.origin.message, 1)),
            origin: read.origin,
            said: read.said.into_iter().map(fresh).collect(),
            before: read.before,
            after: read.after,
            starts: Vec::new(),
            look: 0,
        }
    }

    /// The message and the row of it that stand at `row`, as the last frame laid them out.
    fn place_of(&self, row: usize) -> Option<(i64, usize)> {
        let i = self.starts.partition_point(|s| *s <= row).checked_sub(1)?;
        Some((self.said.get(i)?.id, row - self.starts[i]))
    }
}

impl Tui {
    /// `/talk task/N`: the talk that work came from.
    pub(crate) fn open_talk(&mut self, arg: &str) -> Reply {
        self.refresh();
        let id = arg.strip_prefix("task/").and_then(|n| n.parse().ok());
        let task = TaskId(id.ok_or_else(|| Phrase::of(|l| l.behind.say_which))?);
        if self.snap.task(task).is_none() || self.snap.talks.contains(&task) {
            return Err(Phrase::of(|l| l.behind.no_such_work(&task)));
        }
        let page = self.talk_page(task)?;
        self.close_pages();
        self.show_task(task)?;
        self.open_page(page);
        Ok(Phrase::default())
    }

    pub(crate) fn talk_page(&mut self, task: TaskId) -> Result<Page, Phrase> {
        let read = self.read_now(move |conn| {
            let conn = conn.ok_or_else(|| Phrase::of(|l| l.behind.nothing_yet))?;
            Opened::read(conn, task).map_err(|e| Phrase::from(e.to_string()))
        });
        let read = read.ok_or_else(|| Phrase::of(|l| l.behind.unread))??;
        let page = read.map(|read| Page::Talk(Box::new(Behind::new(task, read))));
        page.ok_or_else(|| Phrase::of(|l| l.behind.no_talk))
    }

    /// The page on top is a talk.
    pub(crate) fn reads_a_talk(&self) -> bool {
        self.sheet()
            .is_some_and(|s| matches!(s.page, Page::Talk(_)))
    }

    /// The talk that is open on top, and its first row on screen, its rows, and how many had room.
    fn talk_open(&mut self) -> Option<(&mut Behind, usize, usize, usize)> {
        let sheet = self.sheet_mut()?;
        let Sheet {
            page: Page::Talk(b),
            top,
            rows,
            height,
        } = sheet
        else {
            return None;
        };
        Some((b, *top, *rows, *height))
    }

    /// Reads on when the end of what was read is near: called after each key on the page.
    pub(crate) fn talk_goes_on(&mut self, k: KeyEvent) {
        let Some((b, top, rows, height)) = self.talk_open() else {
            return;
        };
        let (up, down) = match k.code {
            KeyCode::Home => (b.before, false),
            KeyCode::End => (false, b.after),
            KeyCode::Up | KeyCode::PageUp => (b.before && top < height, false),
            _ => (false, b.after && top + 2 * height >= rows),
        };
        let (first, last) = match (b.said.first(), b.said.last()) {
            (Some(first), Some(last)) => (first.id, last.id),
            _ => return,
        };
        // to the very beginning, or the very end
        let goes = matches!(k.code, KeyCode::Home | KeyCode::End);
        if up || down {
            let from = if up { first } else { last };
            let place = b.top.or_else(|| b.place_of(top));
            let read = self.read_now(move |conn| {
                let mut out: (Vec<Found>, bool) = (Vec::new(), true);
                let mut from = from;
                while out.1 {
                    let (read, more) = beside(conn?, from, down).ok()?;
                    let end = if down { read.last() } else { read.first() };
                    from = end.map_or(from, |(id, _)| *id);
                    out.1 = more;
                    match down {
                        true => out.0.extend(read),
                        false => drop(out.0.splice(0..0, read)),
                    }
                    if !goes {
                        break;
                    }
                }
                Some(out)
            });
            let read = read.flatten();
            let Some((b, ..)) = self.talk_open() else {
                return;
            };
            let Some((read, more)) = read else {
                self.notice = Some((self.lang.behind.rest_unread.into(), true));
                return;
            };
            match down {
                true => {
                    b.after = more;
                    b.said.extend(read.into_iter().map(fresh));
                }
                false => {
                    b.before = more;
                    b.said.splice(0..0, read.into_iter().map(fresh));
                    b.top = place;
                }
            }
        }
        let Some((b, ..)) = self.talk_open().filter(|_| goes) else {
            return;
        };
        b.top = match k.code {
            KeyCode::Home => b.said.first().map(|m| (m.id, 0)),
            _ => b.said.last().map(|m| (m.id, usize::MAX)),
        };
    }

    /// Takes in what was said since in the talk that is open, and what became of what it offered.
    pub(crate) fn talk_reads_on(&mut self) {
        let Some((b, ..)) = self.talk_open() else {
            return;
        };
        let open = b.said.iter().filter(|m| !settled(&m.what));
        let open: Vec<i64> = open.map(|m| m.id).collect();
        let last = b.said.last().filter(|_| !b.after).map(|m| m.id);
        let task = b.task;
        let read = move |conn: Option<&Connection>| {
            let conn = conn?;
            let again = open.into_iter().map(|id| message(conn, id));
            let again = again.collect::<rusqlite::Result<Vec<_>>>().ok()?;
            let new = last.map(|last| (last, beside(conn, last, true)));
            Some((again, new))
        };
        self.read_aside(read, move |tui, read| {
            // else it is read again with the next news
            let Some((again, new)) = read else { return };
            let Some((b, ..)) = tui.talk_open().filter(|(b, ..)| b.task == task) else {
                return;
            };
            for (id, what) in again {
                if let Some(was) = b.said.iter_mut().find(|was| was.id == id)
                    && was.what != what
                {
                    *was = fresh((id, what));
                }
            }
            if let Some((last, Ok((new, more)))) = new
                && b.said.last().is_some_and(|m| m.id == last)
            {
                b.said.extend(new.into_iter().map(fresh));
                b.after = more;
            }
            tui.dirty = true;
        });
    }
}
