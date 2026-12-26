//! A piece of work, opened: what was asked, then what its crew says and does, as it happens. It
//! reads like the talk, and finished work reads the same way. Everything comes from the ledger;
//! the newest is read first, and what is older only when somebody scrolls up to it.

use std::collections::BTreeMap;
use std::time::Instant;

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use rusqlite::{Connection, params};
use theseus_lang::{Lang, Phrase};
use theseus_ledger::{
    Agreed, ExecutionId, PetitionId, Spend, SpendOf, Status, TaskId, TaskStatus, Told as Word,
    WordId,
};

use crate::acts::State;
use crate::app::{Choice, Tui};
use crate::behind::{self, Origin};
use crate::changed::{self, Brief};
use crate::reader::{self, Cite, Task, collect, json};
use crate::sheet::Page;
use crate::steps::{self, Detail, Step};
use crate::story::{self, Told};
use crate::talk::{self, Reply};
use crate::ui::chat::Said;
use crate::ui::read::WasRead;

/// How many entries are read at a time.
const PAGE: usize = 120;

/// Where an entry stands: its time, its kind where two have the same, and its id.
pub(crate) type Place = (String, i64, i64);

/// What the cursor can be on: an entry, or the n-th part it was split into.
pub(crate) type Spot = (Place, usize);

pub(crate) enum What {
    /// How the work came to be, or while there is older to read, that there is.
    Begun,
    /// The crew's own words.
    Words(String),
    /// A step, what it asked, and the parts it split off.
    Step(Box<Step>, Vec<PetitionId>, Vec<TaskId>),
    /// What was said about the work, with what Theseus answered. Its crew does not hear it.
    Asked(Box<talk::What>),
    /// What the user said to the crew, or to the work above it, by its title.
    Told(Box<Word>, Option<String>),
    /// Another run took over, and why.
    Turned(Phrase),
    /// What came of it, where it ended.
    Ended,
    /// Nothing to show: what a tool sent back.
    Nothing,
}

/// An entry as it was read.
type Found = (Place, What);

pub(crate) struct Entry {
    pub place: Place,
    pub what: What,
    /// Unfolded, with everything the step did.
    pub open: Option<Vec<Detail>>,
    /// Its rows as they were drawn last, and which of them the cursor can be on.
    pub rows: Option<Vec<Said>>,
    pub spots: Vec<(usize, usize)>,
}

impl Entry {
    fn new(place: Place, what: What) -> Entry {
        Entry {
            place,
            what,
            open: None,
            rows: None,
            spots: Vec::new(),
        }
    }
}

/// How a piece of work goes on: what came since [`Known`], and what of that had not ended.
struct Since {
    known: Known,
    new: Vec<Found>,
    /// With the parts of the steps that are unfolded.
    again: Vec<(Place, What, Option<Vec<Detail>>)>,
    takes: bool,
    spend: Spend,
    mark: i64,
    /// `None`: as it was.
    changed: Option<Option<Brief>>,
    report: Option<Phrase>,
    ran: Option<(i64, Option<i64>, Option<String>)>,
}

/// What a page has already, as far as it takes to read on.
struct Known {
    task: TaskId,
    last: Place,
    mark: i64,
    /// What was said, also to its crew, of which more may come, and the steps that have not ended, with whether they
    /// are unfolded.
    said: Vec<Place>,
    steps: Vec<(Place, ExecutionId, bool)>,
}

/// What there is before an entry, and whether there is still more before that.
type Older = (Vec<Found>, bool);

/// All it takes to open a page.
/// How a piece of work came to be, in each language.
type Begun = [Vec<Told>; Lang::ALL.len()];

pub(crate) struct Opened {
    task: TaskId,
    begun: Begun,
    from: Option<Origin>,
    agreed: Agreed,
    older: Older,
    since: Since,
}

pub(crate) struct Session {
    pub task: TaskId,
    /// How it came to be, and what was agreed about it.
    begun: Begun,
    /// Where in a talk it was offered.
    pub from: Option<Origin>,
    pub agreed: Agreed,
    pub entries: Vec<Entry>,
    /// There is more before the first entry.
    pub older: bool,
    pub spend: Spend,
    pub changed: Option<Brief>,
    /// What is typed here goes to its crew.
    pub takes: bool,
    /// Grows with what is on record about its files.
    mark: i64,
    /// What it reported, or what ended it.
    pub report: Option<Phrase>,
    /// When its first run began and its last ended.
    pub ran: Option<(i64, Option<i64>, Option<String>)>,

    /// The first row on screen, as an entry and a row of it. `None` follows the newest.
    pub top: Option<(Place, usize)>,
    pub at: Option<Spot>,
    pub pick: Option<Choice>,
    /// The next frame brings the cursor into sight.
    pub reveal: bool,
    /// The words that the pick takes were not all on the screen yet. Enter goes on to them, with
    /// the next frame.
    pub hidden: bool,
    pub goes_on: bool,
    pub read: WasRead,
    /// How the last frame was laid out: the first row of each entry, the first row on screen, how
    /// many rows there are, and how many had room.
    pub starts: Vec<usize>,
    pub first: usize,
    pub rows: usize,
    pub height: usize,
    /// What the rows were drawn for: a width, and a palette.
    pub look: u64,

    /// It is being read on, and once more after that, for there is more by now.
    reads: bool,
    again: bool,
    /// What is older is being read.
    reads_back: bool,
}

/// The entries of the runs of a Task: what was said (0) and what was run (1), and that a run
/// followed another (-1). With them what the user said about it (2) and to its crew (3), and what
/// its runs heard of what was said to the work above it (4).
const STREAM: &str = "WITH own (id, started_at, first) AS (
      SELECT id, started_at, id = min(id) OVER () FROM runs WHERE task_id = ?1),
    stream (at, kind, id) AS (
      SELECT s.at, 0, s.id FROM own o JOIN session_entries s ON s.run_id = o.id
        WHERE s.kind = 'message'
      UNION ALL SELECT e.started_at, 1, e.id FROM own o JOIN run_calls c ON c.run_id = o.id
        JOIN executions e ON e.id = c.execution_id
      UNION ALL SELECT started_at, -1, id FROM own WHERE NOT first
      {asked} {told})
    SELECT at, kind, id FROM stream";
const ASKED: &str = "UNION ALL SELECT at, 2, id FROM talk WHERE work = ?1";
const TOLD: &str = "UNION ALL SELECT at, 3, id FROM words WHERE task_id = ?1
      UNION ALL SELECT min(h.at), 4, h.word FROM own o JOIN heard h ON h.run_id = o.id
        JOIN words w ON w.id = h.word WHERE w.task_id <> ?1 GROUP BY h.word";

impl Opened {
    pub fn read(conn: &Connection, task: &Task) -> rusqlite::Result<Opened> {
        let older = before(conn, task.id, &("~".into(), 0, 0))?;
        let known = Known {
            task: task.id,
            last: older.0.last().map_or(BEGUN, |(place, _)| place.clone()),
            mark: 0,
            said: Vec::new(),
            steps: Vec::new(),
        };
        Ok(Opened {
            task: task.id,
            begun: Lang::ALL.map(|lang| story::begun(conn, task, lang)),
            from: behind::origin(conn, task.id),
            agreed: theseus_ledger::agreed(conn, task.id).unwrap_or_default(),
            since: since(conn, known)?,
            older,
        })
    }
}

/// Where stands how it came to be.
const BEGUN: Place = (String::new(), -2, 0);

/// Where stands what came of it: after all that its runs did until `at`, and before what was said
/// from then on.
fn ended(at: Option<&str>) -> Place {
    (at.unwrap_or("~").into(), 2, 0)
}

/// Reads what is before `place`.
fn before(conn: &Connection, task: TaskId, place: &Place) -> rusqlite::Result<Older> {
    let mut places = places(
        conn,
        "WHERE (at, kind, id) < (?2, ?3, ?4) ORDER BY at DESC, kind DESC, id DESC",
        task,
        place,
    )?;
    let more = places.len() == PAGE;
    places.reverse();
    Ok((entries(conn, task, places)?, more))
}

/// Reads what came since, and what had not ended once more.
fn since(conn: &Connection, known: Known) -> rusqlite::Result<Since> {
    let task = known.task;
    let (mut new, mut last): (Vec<Found>, _) = (Vec::new(), known.last.clone());
    loop {
        let which = "WHERE (at, kind, id) > (?2, ?3, ?4) ORDER BY at, kind, id";
        let places = places(conn, which, task, &last)?;
        let more = places.len() == PAGE;
        new.extend(entries(conn, task, places)?);
        match new.last() {
            Some((place, _)) if more => last = place.clone(),
            _ => break,
        }
    }
    let said = entries(conn, task, known.said.clone())?.into_iter();
    let mut again: Vec<_> = said.map(|(place, what)| (place, what, None)).collect();
    if !known.steps.is_empty() {
        let parts = parts(conn, task)?;
        for (place, id, open) in &known.steps {
            let step = steps::read(conn, *id)?;
            let details = open.then(|| steps::details(conn, &step)).transpose()?;
            let what = What::Step(
                Box::new(step),
                questions(conn, *id)?,
                split_off(&parts, *id),
            );
            again.push((place.clone(), what, details));
        }
    }
    let mark = changed::mark(conn, task).unwrap_or(0);
    Ok(Since {
        new,
        again,
        takes: theseus_ledger::takes_words(conn, task).unwrap_or(false),
        spend: reader::spend(conn, SpendOf::Task(task)),
        mark,
        changed: (mark != known.mark).then(|| changed::brief(conn, task)),
        report: talk::report(conn, task.0)?,
        ran: conn.query_row(
            "SELECT CAST(strftime('%s', min(started_at)) AS INTEGER),
               CASE WHEN count(*) = count(ended_at)
                 THEN CAST(strftime('%s', max(ended_at)) AS INTEGER) END, max(ended_at)
             FROM runs WHERE task_id = ?1",
            [task.0],
            |r| {
                let from: Option<i64> = r.get(0)?;
                let (to, at) = (r.get(1)?, r.get(2)?);
                Ok(from.map(|from| (from, to, at)))
            },
        )?,
        known,
    })
}

impl Session {
    fn new(read: Opened) -> Session {
        let mut out = Session {
            task: read.task,
            begun: read.begun,
            from: read.from,
            agreed: read.agreed,
            entries: vec![Entry::new(BEGUN, What::Begun)],
            older: false,
            spend: Spend::default(),
            changed: None,
            takes: false,
            mark: 0,
            report: None,
            ran: None,
            top: None,
            at: None,
            pick: None,
            reveal: false,
            hidden: false,
            goes_on: false,
            read: WasRead::default(),
            starts: Vec::new(),
            first: 0,
            rows: 0,
            height: 0,
            look: 0,
            reads: false,
            again: false,
            reads_back: false,
        };
        out.precede(read.older);
        out.go_on(read.since);
        out
    }

    /// How it came to be.
    pub fn begun(&self, lang: Lang) -> &[Told] {
        &self.begun[lang as usize]
    }

    /// Nothing is being read any more.
    pub fn forget(&mut self) {
        (self.reads, self.again, self.reads_back) = (false, false, false);
    }

    /// The place of the first entry that was read, and of the last.
    fn ends(&self) -> (Place, Place) {
        let place = |e: Option<&Entry>| e.map_or(BEGUN, |e| e.place.clone());
        let read = || (self.entries[1..].iter()).filter(|e| !matches!(e.what, What::Ended));
        (place(read().next()), place(read().next_back()))
    }

    /// Puts what came of it where it ended, once the page reaches back that far.
    fn place_result(&mut self) {
        self.entries.retain(|e| !matches!(e.what, What::Ended));
        if self.report.is_none() && self.changed.is_none() {
            return;
        }
        let at = match &self.ran {
            Some((_, Some(_), at)) => ended(at.as_deref()),
            _ => ended(None),
        };
        if self.older && at < self.ends().0 {
            return;
        }
        let i = self.entries.partition_point(|e| e.place < at);
        self.entries.insert(i, Entry::new(at, What::Ended));
    }

    /// Takes in what is before the first entry.
    fn precede(&mut self, (found, more): Older) {
        self.older = more;
        let read = found
            .into_iter()
            .map(|(place, what)| Entry::new(place, what));
        self.entries.splice(1..1, read);
        self.entries[0].rows = None;
        self.place_result();
    }

    fn known(&self) -> Known {
        let mut known = Known {
            task: self.task,
            last: self.ends().1,
            mark: self.mark,
            said: Vec::new(),
            steps: Vec::new(),
        };
        for e in &self.entries {
            match &e.what {
                What::Asked(said) if !settled(said) => known.said.push(e.place.clone()),
                What::Told(word, None) if !word.answered && word.passed.is_none() => {
                    known.said.push(e.place.clone());
                }
                // a script that has ended is told once and for all
                What::Step(step, ..) if goes_on(step) => {
                    let step = (e.place.clone(), step.id, e.open.is_some());
                    known.steps.push(step);
                }
                _ => {}
            }
        }
        known
    }

    /// Takes in how it went on.
    fn go_on(&mut self, since: Since) {
        if since.known.last != self.ends().1 {
            // it was read for a page that was closed since
            self.again = true;
            return;
        }
        for e in &mut self.entries {
            if let What::Step(_, asked, split) = &e.what
                && !(asked.is_empty() && split.is_empty())
            {
                // how they stand is news of its own
                e.rows = None;
            }
        }
        for (place, what, details) in since.again {
            let Ok(at) = self.entries.binary_search_by(|e| e.place.cmp(&place)) else {
                continue;
            };
            let e = &mut self.entries[at];
            if e.open.is_some() && details.is_none() {
                // it was unfolded meanwhile
                self.again = true;
                continue;
            }
            if e.open.is_some() {
                e.open = details;
            }
            e.what = what;
            e.rows = None;
        }
        self.entries.retain(|e| !matches!(e.what, What::Ended));
        let new = since.new.into_iter();
        self.entries
            .extend(new.map(|(place, what)| Entry::new(place, what)));
        self.takes = since.takes;
        self.spend = since.spend;
        self.mark = since.mark;
        if let Some(changed) = since.changed {
            self.changed = changed;
        }
        self.report = since.report;
        self.ran = since.ran;
        self.place_result();
    }

    /// The step it is at now.
    pub fn now(&self) -> Option<&Step> {
        self.entries.iter().rev().find_map(|e| match &e.what {
            What::Step(step, ..) if step.status == Status::Running => Some(&**step),
            _ => None,
        })
    }

    /// The newest thing said about it.
    pub fn asked(&self) -> Option<&talk::What> {
        self.entries.iter().rev().find_map(|e| match &e.what {
            What::Asked(said) => Some(&**said),
            _ => None,
        })
    }

    /// Goes to the end, and stays with what comes.
    pub fn follow(&mut self) {
        self.top = None;
        self.at = None;
    }

    /// The place of the row `row`, as the last frame laid them out.
    fn place_of(&self, row: usize) -> Option<(Place, usize)> {
        let i = self.starts.partition_point(|s| *s <= row).checked_sub(1)?;
        if i == 0 && self.older && self.entries.len() > 1 {
            // what is read before it comes between the two
            return Some((self.entries[1].place.clone(), 0));
        }
        Some((self.entries.get(i)?.place.clone(), row - self.starts[i]))
    }

    /// Puts the row `row` on top of the page; at the end it follows what comes.
    pub fn scroll(&mut self, row: usize) {
        let last = self.rows.saturating_sub(self.height);
        self.first = row.min(last);
        self.top = match row < last {
            true => self.place_of(row),
            false => None,
        };
    }

    /// Every spot the cursor can be on, and its row.
    fn spots(&self) -> Vec<(Spot, usize)> {
        let mut out = Vec::new();
        for (e, start) in self.entries.iter().zip(&self.starts) {
            for (n, row) in &e.spots {
                out.push(((e.place.clone(), *n), start + row));
            }
        }
        out
    }

    /// ↑ has nowhere to go on the page any more.
    fn at_top(&self) -> bool {
        let spots = self.spots();
        let next = match &self.at {
            Some(at) => spots.first().is_some_and(|(first, _)| first != at),
            None => spots.iter().any(|(_, row)| *row < self.height),
        };
        self.first == 0 && !self.older && !next
    }

    /// ↑ and ↓: to the next thing that opens when it is in sight, else a row further.
    fn step(&mut self, down: bool) {
        let spots = self.spots();
        let sight = self.first..self.first + self.height;
        let seen = |i: &usize| spots.get(*i).is_some_and(|(_, row)| sight.contains(row));
        let at = self.at.as_ref();
        let here = at.and_then(|at| spots.iter().position(|(s, _)| s == at));
        let here = here.filter(seen);
        let next = match (here, down) {
            (Some(i), true) => Some(i + 1),
            (Some(i), false) => i.checked_sub(1),
            (None, true) => spots.iter().position(|(_, row)| sight.contains(row)),
            (None, false) => spots.iter().rposition(|(_, row)| sight.contains(row)),
        };
        match next.filter(seen) {
            Some(i) => self.at = Some(spots[i].0.clone()),
            None if down => self.scroll(self.first + 1),
            None => self.scroll(self.first.saturating_sub(1)),
        }
    }
}

fn places(
    conn: &Connection,
    which: &str,
    task: TaskId,
    from: &Place,
) -> rusqlite::Result<Vec<Place>> {
    let asked = if talk::talks_of_work(conn) { ASKED } else { "" };
    let told = match reader::has_table(conn, "words")? {
        true => TOLD,
        false => "",
    };
    let stream = STREAM.replace("{asked}", asked).replace("{told}", told);
    let mut stmt = conn.prepare_cached(&format!("{stream} {which} LIMIT {PAGE}"))?;
    let rows = stmt.query_map(params![task.0, from.0, from.1, from.2], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    rows.collect()
}

/// The parts of `task`, by the step that split them off.
fn parts(conn: &Connection, task: TaskId) -> rusqlite::Result<BTreeMap<ExecutionId, Vec<TaskId>>> {
    let mut out: BTreeMap<ExecutionId, Vec<TaskId>> = BTreeMap::new();
    let rows = collect(
        conn,
        "SELECT created_by_execution, id FROM tasks
         WHERE parent = ?1 AND created_by_execution IS NOT NULL ORDER BY id",
        [task.0],
        |r| Ok((ExecutionId(r.get(0)?), TaskId(r.get(1)?))),
    )?;
    for (by, id) in rows {
        out.entry(by).or_default().push(id);
    }
    Ok(out)
}

fn split_off(parts: &BTreeMap<ExecutionId, Vec<TaskId>>, by: ExecutionId) -> Vec<TaskId> {
    parts.get(&by).cloned().unwrap_or_default()
}

fn questions(conn: &Connection, id: ExecutionId) -> rusqlite::Result<Vec<PetitionId>> {
    collect(
        conn,
        "SELECT id FROM petitions WHERE execution_id = ?1 ORDER BY id",
        [id.0],
        |r| r.get(0).map(PetitionId),
    )
}

fn entries(conn: &Connection, task: TaskId, places: Vec<Place>) -> rusqlite::Result<Vec<Found>> {
    if places.is_empty() {
        return Ok(Vec::new());
    }
    let parts = parts(conn, task)?;
    let mut out = Vec::new();
    for place in places {
        let what = match place.1 {
            0 => {
                // what tools sent back may be long, and is not read
                let body: Option<String> = conn.query_row(
                    "SELECT CASE json_extract(body, '$.role') WHEN 'assistant' THEN body END
                     FROM session_entries WHERE id = ?1",
                    [place.2],
                    |r| r.get(0),
                )?;
                match talk::assistant_text(&json(0, body)?.unwrap_or_default()) {
                    text if text.is_empty() => What::Nothing,
                    text => What::Words(text),
                }
            }
            1 => {
                let id = ExecutionId(place.2);
                let step = Box::new(steps::read(conn, id)?);
                What::Step(step, questions(conn, id)?, split_off(&parts, id))
            }
            2 => What::Asked(Box::new(talk::message(conn, place.2)?)),
            3 => What::Told(Box::new(told(conn, place.2)?), None),
            4 => {
                let mut word = told(conn, place.2)?;
                word.heard.retain(|h| h.task == task);
                let to = reader::task(conn, word.word.task).map(|t| t.title);
                What::Told(Box::new(word), Some(to.unwrap_or_default()))
            }
            _ => What::Turned(turned(conn, task, place.2)?),
        };
        out.push((place, what));
    }
    Ok(out)
}

/// The word `id`, and how far it came.
fn told(conn: &Connection, id: i64) -> rusqlite::Result<Word> {
    let word = theseus_ledger::told_word(conn, WordId(id));
    word.ok()
        .flatten()
        .ok_or(rusqlite::Error::QueryReturnedNoRows)
}

/// Its script has not ended.
fn goes_on(step: &Step) -> bool {
    matches!(step.status, Status::Running | Status::Parked)
}

/// Nothing more comes of a message: it was answered, and nothing in the answer waits for a pick.
pub(crate) fn settled(said: &talk::What) -> bool {
    let talk::What::Said {
        reply,
        offers,
        acts,
        ..
    } = said
    else {
        return true;
    };
    matches!(reply, Reply::Given { .. })
        && offers.iter().all(|o| o.status != TaskStatus::Proposed)
        && acts.iter().all(|a| match &a.state {
            State::Open => false,
            State::Chosen(_, came) => came.is_some(),
            _ => true,
        })
}

/// What came between `run` and the one before it.
fn turned(conn: &Connection, task: TaskId, run: i64) -> rusqlite::Result<Phrase> {
    let model = |id: i64| -> rusqlite::Result<(String, Option<String>)> {
        conn.query_row("SELECT model, stop FROM runs WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
    };
    let before: i64 = conn.query_row(
        "SELECT max(id) FROM runs WHERE task_id = ?1 AND id < ?2",
        [task.0, run],
        |r| r.get(0),
    )?;
    let ((was, stop), (now, _)) = (model(before)?, model(run)?);
    let why = json(0, stop)?.and_then(|stop| talk::failure(&stop));
    Ok(Phrase::with(|lang| match (&why, was == now) {
        (Some(why), false) => lang.work.went_on(&was, &why.is(lang), &now),
        (Some(why), true) => lang.work.began_again(&why.is(lang)),
        (None, _) => lang.work.taken_over(&now),
    }))
}

/// What each piece of work is at now, and since when.
pub(crate) type Doing = BTreeMap<TaskId, (Phrase, i64)>;

pub(crate) fn doing(conn: &Connection, snap: &reader::Snapshot) -> Doing {
    let runs = |e: &&reader::Exec| e.status == Status::Running;
    (snap.execs.iter().filter(runs))
        .filter_map(|e| {
            let task = snap.exec_task.get(&e.id)?;
            Some((*task, steps::now(conn, e.id).ok()??))
        })
        .collect()
}

impl Tui {
    /// Opens `task` over the view, at its newest row.
    pub(crate) fn open_work(&mut self, id: TaskId) {
        let read = self.read_now(move |conn| {
            let task = reader::task(conn?, id)?;
            Some(Opened::read(conn?, &task))
        });
        match read {
            Some(Some(Ok(read))) => {
                self.sessions.insert(id, Session::new(read));
                self.open_page(Page::Work(id));
            }
            Some(Some(Err(e))) => self.unread_work(&e),
            Some(None) => self.notice = Some((self.lang.note.no_record.into(), false)),
            None => self.notice = Some((self.lang.note.unread.into(), true)),
        }
    }

    fn unread_work(&mut self, e: &rusqlite::Error) {
        self.notice = Some((self.lang.note.cannot_read(&e), true));
        self.dirty = true;
    }

    /// The work whose page is on top.
    pub(crate) fn work_open(&self) -> Option<TaskId> {
        match self.sheet()?.page {
            Page::Work(task) => Some(task),
            _ => None,
        }
    }

    /// Reads on in the pieces of work that are open.
    pub(crate) fn read_on(&mut self) {
        let open = self.sheets.open_work();
        self.sessions.retain(|task, _| open.contains(task));
        for task in open {
            self.read_on_in(task);
        }
        self.talk_reads_on();
    }

    fn read_on_in(&mut self, task: TaskId) {
        let Some(s) = self.sessions.get_mut(&task) else {
            return;
        };
        if std::mem::replace(&mut s.reads, true) {
            s.again = true;
            return;
        }
        let known = s.known();
        let read = |conn: Option<&Connection>| conn.map(|conn| since(conn, known));
        self.read_aside(read, move |tui, read| {
            let Some(s) = tui.sessions.get_mut(&task) else {
                return;
            };
            s.reads = false;
            match read {
                Some(Ok(since)) => s.go_on(since),
                Some(Err(e)) => tui.unread_work(&e),
                None => {}
            }
            tui.dirty = true;
            let again = |s: &mut Session| std::mem::take(&mut s.again);
            if tui.sessions.get_mut(&task).is_some_and(again) {
                tui.read_on_in(task);
            }
        });
    }

    /// What can be done now about how the work `task` stands.
    pub(crate) fn work_acts(&self, task: TaskId) -> Vec<(Choice, String)> {
        let mut out: Vec<(Choice, String)> = Vec::new();
        let mut put = |c: Choice, word: &str| out.push((c, word.to_owned()));
        let Some(t) = self.snap.task(task) else {
            return out;
        };
        match t.status {
            TaskStatus::Proposed => {
                // in whichever talk it was offered
                let offer = self.snap.offered.iter().find(|o| o.task == task);
                if let Some(o) = offer.filter(|o| o.follows.is_none()) {
                    put(Choice::Start(task), self.lang.act.start_it);
                    if !o.put_off {
                        put(Choice::Later(task), self.lang.act.not_yet);
                    }
                }
            }
            TaskStatus::Active => {
                if let Some(parts) = self.parts_to_start().get(&task)
                    && let Some(words) = self.start_parts_word(parts)
                {
                    put(Choice::Parts(task), &words);
                }
                // its parts are here already
                let acts = self.under_way(task).into_iter();
                for c in acts.filter(|c| !matches!(c, Choice::ShowParts(_))) {
                    put(
                        c,
                        match c {
                            Choice::Continue(_) => self.lang.act.continue_it,
                            _ => self.lang.act.stop_it,
                        },
                    );
                }
            }
            _ if self.undone().contains(&task) => {
                let cut_short = self.was_cut_short(task);
                let again = crate::sea::again_word(t.was_stopped(), cut_short, self.lang);
                put(Choice::Again(task), again);
            }
            _ => {}
        }
        out
    }

    /// The same with what there is to read, and what it asks, the first thing first.
    pub(crate) fn work_choices(&self, task: TaskId) -> Vec<(Choice, String)> {
        let mut out = self.work_acts(task);
        let mut put = |c: Choice, word: &str| out.push((c, word.to_owned()));
        if self
            .sessions
            .get(&task)
            .is_some_and(|s| s.changed.is_some())
        {
            put(Choice::Changes(task), self.lang.act.show_changes);
        }
        put(Choice::WhyWork(task), self.lang.act.why);
        // what Theseus offers in its answer about it
        let mut offered = self.offered_here(task);
        // two buttons of one name in a row: that one is the answer to what Theseus asks
        for (_, word) in &mut offered {
            if out.iter().any(|(_, own)| own == word) {
                *word = self.lang.act.yes(word);
            }
        }
        offered.append(&mut out);
        out = offered;
        // what it asks comes before everything else
        let held = self
            .held
            .as_ref()
            .filter(|h| self.snap.work_of(h.petition).is_some_and(|t| t.id == task));
        let mut first = match held {
            Some(_) => self.held_choices(),
            None => {
                (self.asked_by(task).first()).map_or_else(Vec::new, |p| self.question_choices(*p))
            }
        };
        first.append(&mut out);
        // it stands on top of the page, under the title
        if self.sessions.get(&task).is_some_and(|s| s.from.is_some()) {
            first.push((Choice::Talk(task), self.lang.behind.open_it.to_owned()));
        }
        first
    }

    /// What waits for a pick in the newest answer about `task`.
    pub(crate) fn offered_here(&self, task: TaskId) -> Vec<(Choice, String)> {
        let asked = self.sessions.get(&task).and_then(Session::asked);
        let Some(talk::What::Said { offers, acts, .. }) = asked else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for o in offers.iter().filter(|o| o.status == TaskStatus::Proposed) {
            if o.follows.is_none() {
                let title = reader::short(&o.title, 24);
                out.push((Choice::Start(o.task), self.lang.act.start(&title)));
                if !o.put_off {
                    out.push((Choice::Later(o.task), self.lang.act.not_yet.to_owned()));
                }
            }
        }
        for a in acts.iter().filter(|a| a.state == State::Open) {
            if a.look {
                out.push((Choice::Look(a.id), self.lang.card.open_it.to_owned()));
                continue;
            }
            let can = |n: &usize| !self.moot.contains_key(&(a.id, *n));
            let before = out.len();
            for n in (0..a.options.len()).filter(can) {
                out.push((
                    Choice::Do(a.id, n),
                    a.options[n].button.is(self.lang).to_owned(),
                ));
            }
            if out.len() > before {
                out.push((Choice::NotNow(a.id), self.lang.card.not_now.to_owned()));
            }
        }
        out
    }

    /// The questions of `task` that wait.
    pub(crate) fn asked_by(&self, task: TaskId) -> Vec<PetitionId> {
        let open = self.snap.open_petitions().map(|p| p.id);
        open.filter(|p| self.snap.work_of(*p).is_some_and(|t| t.id == task))
            .collect()
    }

    /// The keys of opened work. `false`: Esc, which goes back.
    pub(crate) fn session_key(&mut self, task: TaskId, k: KeyEvent) -> bool {
        let choices: Vec<Choice> = self
            .work_choices(task)
            .into_iter()
            .map(|(c, _)| c)
            .collect();
        let Some(s) = self.sessions.get_mut(&task) else {
            return false;
        };
        let picked = s.pick.and_then(|p| choices.iter().position(|c| *c == p));
        s.pick = picked.map(|i| choices[i]);
        let page = s.height.saturating_sub(2).max(1);
        match k.code {
            KeyCode::Left | KeyCode::Right if !choices.is_empty() => {
                let last = choices.len() - 1;
                let to = match (picked, k.code) {
                    (None, _) => 0,
                    (Some(i), KeyCode::Left) => i.saturating_sub(1),
                    (Some(i), _) => (i + 1).min(last),
                };
                s.pick = Some(choices[to]);
            }
            KeyCode::Enter
                if (s.pick).is_some_and(|c| c.takes_words() && !s.read.whole(c.card())) =>
            {
                s.goes_on = true;
                self.chat.went_on = Some(Instant::now());
            }
            KeyCode::Enter if s.pick.is_some() => {
                let choice = s.pick.take();
                if let Some(choice) = choice {
                    self.do_here(choice);
                }
            }
            KeyCode::Enter => match s.at.clone() {
                Some(spot) => self.unfold(task, &spot),
                None => {
                    let how = self.lang.keys.where_to_go;
                    self.notice = Some((how.into(), false));
                }
            },
            // it lies between the title and the first row
            KeyCode::Down if s.pick == Some(Choice::Talk(task)) => s.pick = None,
            KeyCode::Up if s.at_top() && choices.contains(&Choice::Talk(task)) => {
                s.pick = Some(Choice::Talk(task));
            }
            KeyCode::Up | KeyCode::Down => {
                s.pick = None;
                s.step(k.code == KeyCode::Down);
            }
            KeyCode::PageUp => s.scroll(s.first.saturating_sub(page)),
            KeyCode::PageDown => s.scroll(s.first + page),
            KeyCode::Home => s.scroll(0),
            KeyCode::End => s.scroll(usize::MAX),
            KeyCode::Esc if s.pick.is_some() => s.pick = None,
            KeyCode::Esc => return false,
            _ => {}
        }
        self.read_older(task);
        true
    }

    /// The keys that do something now on the page of `task`.
    pub(crate) fn session_keys(&self, task: TaskId) -> Vec<(String, String)> {
        let pair = |(k, l): (&str, &str)| (k.to_owned(), l.to_owned());
        let Some(s) = self.sessions.get(&task) else {
            return vec![pair(("Esc", self.lang.keys.back))];
        };
        if s.pick.is_some() {
            let enter = match s.pick {
                _ if s.hidden => self.lang.keys.show_it,
                Some(Choice::Reply(..) | Choice::Send | Choice::Verdict(..)) => {
                    self.lang.keys.answer_final
                }
                Some(Choice::Talk(_)) => self.lang.keys.open_it,
                _ => self.lang.keys.do_it,
            };
            let mut keys = vec![
                ("Enter", enter),
                ("←→", self.lang.keys.choose),
                ("Esc", self.lang.keys.leave_it),
            ];
            if self.work_choices(task).len() < 2 {
                keys.remove(1);
            }
            return keys.into_iter().map(pair).collect();
        }
        let on = s.at.as_ref().and_then(|(place, n)| {
            let e = s.entries.iter().find(|e| e.place == *place)?;
            Some(match (n, &e.open) {
                (0, Some(_)) => self.lang.keys.fold,
                (0, None) => self.lang.keys.show_all,
                _ => self.lang.keys.open_part,
            })
        });
        let mut out: Vec<_> = on.map(|word| pair(("Enter", word))).into_iter().collect();
        out.push(pair(("Esc", self.lang.keys.back)));
        if !self.work_choices(task).is_empty() {
            out.push(pair(("←→", self.lang.keys.choose)));
        }
        // there is more than fits, or something to go to
        if s.rows > s.height || s.spots().len() > usize::from(s.at.is_some()) {
            out.push(pair(("↑↓", self.lang.keys.read)));
        }
        out
    }

    /// Reads what is older once its beginning is near, in time for whoever holds PgUp.
    fn read_older(&mut self, task: TaskId) {
        const NEAR: usize = 3;
        let Some(s) = self.sessions.get_mut(&task) else {
            return;
        };
        let far = s.first > s.height * NEAR;
        if far || !s.older || s.reads_back {
            return;
        }
        s.reads_back = true;
        let first = s.ends().0;
        let from = first.clone();
        let read = move |conn: Option<&Connection>| conn.map(|conn| before(conn, task, &from));
        self.read_aside(read, move |tui, read| {
            let Some(s) = tui.sessions.get_mut(&task) else {
                return;
            };
            s.reads_back = false;
            match read {
                // else it was read for a page that was closed since
                Some(Ok(older)) if s.ends().0 == first => s.precede(older),
                Some(Err(e)) => {
                    s.older = false;
                    tui.unread_work(&e);
                }
                _ => {}
            }
            tui.dirty = true;
        });
    }

    /// Opens the step or the part under the cursor, or folds the step again.
    fn unfold(&mut self, task: TaskId, (place, n): &Spot) {
        let entries = self.sessions.get(&task).map(|s| &s.entries);
        let e = entries.and_then(|all| all.iter().find(|e| e.place == *place));
        let Some((e, What::Step(step, _, parts))) = e.map(|e| (e, &e.what)) else {
            return;
        };
        let (step, open) = (step.clone(), e.open.is_some());
        if let Some(part) = n.checked_sub(1) {
            if let Some(part) = parts.get(part).copied() {
                self.open_work(part);
            }
            return;
        }
        let details = match open {
            true => None,
            false => self
                .read_now(move |conn| steps::details(conn?, &step).ok())
                .flatten(),
        };
        let Some(s) = self.sessions.get_mut(&task) else {
            return;
        };
        let Some(e) = s.entries.iter_mut().find(|e| e.place == *place) else {
            return;
        };
        e.open = details;
        e.rows = None;
        s.reveal = true;
        if s.top.is_none() {
            // what opens grows downward from the row under the cursor
            s.top = s.place_of(s.first);
        }
    }

    /// Does what was picked, and stays on the page.
    pub(crate) fn do_here(&mut self, choice: Choice) {
        let reply = match choice {
            Choice::Changes(task) => match self.changes_page(task) {
                Ok(Some(page)) => return self.open_page(page),
                Ok(None) => Ok(Phrase::of(|l| l.changes.nothing)),
                Err(e) => Err(e),
            },
            Choice::Talk(task) => match self.talk_page(task) {
                Ok(page) => return self.open_page(page),
                Err(e) => Err(e),
            },
            Choice::WhyWork(task) => return self.read_why(Cite::Task(task)),
            Choice::Start(task) | Choice::Later(task) => {
                let start = matches!(choice, Choice::Start(_));
                let plans = start && self.promises(task);
                self.has_engine(move |b| b.decide(task, start, plans))
            }
            Choice::Parts(task) => match self.start_parts(task) {
                Some(line) => self.submits(&line),
                None => return,
            },
            Choice::Do(card, n) => self.has_engine(move |b| b.choose(card, Some(n))),
            Choice::NotNow(card) => self.has_engine(move |b| b.choose(card, None)),
            Choice::Look(_) => return self.pick(choice),
            Choice::Stop(task) => self.submits(&format!("/stop {task}")),
            Choice::Continue(task) => self.submits(&format!("/resume {task}")),
            Choice::Again(task) => self.again(task),
            _ => return self.choose_answer(choice),
        };
        self.notice = match reply {
            Ok(said) if said.is_empty() => None,
            Ok(said) => Some((said.is(self.lang).to_owned(), false)),
            Err(why) => Some((format!("✗ {}", why.is(self.lang)), true)),
        };
        self.refresh();
    }
}
