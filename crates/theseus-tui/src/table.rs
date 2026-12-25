//! Rows of the ledger in the order of their ids, so that one is found without a look at them all.
//! A screen asks for a row many times over; walking them once for each row on it is what makes a
//! long ledger slow.

/// A row that has an id of its own.
pub trait Keyed {
    type Id: Copy + Ord;
    fn id(&self) -> Self::Id;
}

/// Rows, oldest first. It is no slice on purpose: a row is found with [`Table::get`].
#[derive(Debug, Clone, PartialEq)]
pub struct Table<T>(Vec<T>);

impl<T> Default for Table<T> {
    fn default() -> Table<T> {
        Table(Vec::new())
    }
}

impl<T: Keyed> Table<T> {
    pub fn new(mut rows: Vec<T>) -> Table<T> {
        rows.sort_by_key(T::id);
        Table(rows)
    }

    pub fn get(&self, id: T::Id) -> Option<&T> {
        let at = self.0.binary_search_by(|row| {
            looked_at();
            row.id().cmp(&id)
        });
        at.ok().map(|i| &self.0[i])
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.0.iter().inspect(|_| looked_at())
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.0.iter_mut()
    }
}

/// Something was worked on that there may be many of: tests count these ([`looks`]), and not
/// milliseconds, which say as much of the computer as of the code.
#[cfg(not(test))]
pub fn looked_at() {}

#[cfg(test)]
thread_local!(static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

#[cfg(test)]
pub fn looked_at() {
    LOOKED.set(LOOKED.get() + 1);
}

/// How many rows were looked at, or laid out, while `f` ran.
#[cfg(test)]
pub fn looks(f: impl FnOnce()) -> usize {
    LOOKED.set(0);
    f();
    LOOKED.get()
}

/// An engine for tests that look at the screen and ask it for nothing.
#[cfg(test)]
pub(crate) struct Quiet;

#[cfg(test)]
impl crate::Bridge for Quiet {
    fn submit(&mut self, _: &str) -> crate::Reply {
        Ok(String::new())
    }
    fn answer_petition(&mut self, _: theseus_ledger::PetitionId, _: &str) -> crate::Reply {
        Ok(String::new())
    }
    fn request_correction(&mut self, _: theseus_ledger::EntryId, _: &str) -> crate::Reply {
        Ok(String::new())
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    use serde_json::json;
    use theseus_ledger::{Attempt, EntryKind, Ledger, NewRun, Origin, PlankSet};

    use super::{Quiet, looks};
    use crate::reader::Reader;
    use crate::{Tui, TuiOptions, View};

    /// A ledger of `n` Tasks, each with a run, a step and a question: ten are under way, and five
    /// of those wait for the answer.
    fn ship(dir: &std::path::Path, n: usize) -> Tui {
        let db = dir.join(format!("{n}.sqlite"));
        let l = Ledger::open(&db).unwrap();
        let talk = l.open_conversation("Talk", "world.md").unwrap();
        for i in 0..20 {
            l.say(talk, &format!("Message {i}"), None).unwrap();
        }
        let conn = rusqlite::Connection::open(&db).unwrap();
        let (tenth, fifth) = (n / 10, n / 5);
        let sql = format!(
            "BEGIN;
             CREATE TEMP TABLE n AS WITH RECURSIVE n(i) AS
               (SELECT 100 UNION ALL SELECT i + 1 FROM n WHERE i < 99 + {n}) SELECT i FROM n;
             INSERT INTO tasks (id, title, serves, status, parent)
               SELECT i, 'Pear ' || i, 'world.md', iif(i % {tenth} = 0, 'active', 'done'),
                 iif(i % 10 = 9, i - 1, NULL) FROM n;
             INSERT INTO executions (id, code, code_hash, status, origin, plank_set, role)
               SELECT i, '1', 'h', 'parked', 'waking', '{{}}', 'crew' FROM n;
             INSERT INTO runs (id, task_id, origin, role, model, plank_set, status)
               SELECT i, i, 'waking', 'crew', 'm', '{{}}', 'running' FROM n;
             INSERT INTO run_calls SELECT i, 'c', i FROM n;
             INSERT INTO petitions (execution_id, seq, question, answer, answered_at)
               SELECT i, 1, 'Which?', iif(i % {fifth} = 0, NULL, 'this'),
                 iif(i % {fifth} = 0, NULL, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) FROM n;
             COMMIT;"
        );
        conn.execute_batch(&sql).unwrap();
        let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        let mut opts = TuiOptions::new(&db, world, Box::new(Quiet));
        opts.motion = false;
        Tui::new(opts).unwrap()
    }

    /// A ledger of a talk of `n` messages, each with an answer in Markdown, and of `n` pieces of
    /// work besides, each tried twice.
    fn talk(dir: &std::path::Path, n: usize) -> std::path::PathBuf {
        let db = dir.join(format!("talk-{n}.sqlite"));
        let l = Ledger::open(&db).unwrap();
        let talk = l.open_conversation("Talk", "world.md").unwrap();
        let answer = "# So\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nThat is *all*.";
        let answer = json!({"role": "assistant", "content": [{"type": "text", "text": answer}]});
        let end = json!({"reason": "stop", "turns": 1});
        let run = NewRun {
            task: talk,
            origin: Origin::Waking,
            role: "theseus".into(),
            model: "a/b".into(),
            plank_set: PlankSet::default(),
            world: None,
        };
        for i in 0..n {
            let message = l.say(talk, &format!("Message {i}"), None).unwrap();
            let run = l.create_reply(message, &run, &Attempt::default()).unwrap();
            let said = [
                (EntryKind::Message, answer.clone()),
                (EntryKind::End, end.clone()),
            ];
            l.append_session(run, &said).unwrap();
        }
        let conn = rusqlite::Connection::open(&db).unwrap();
        let sql = format!(
            "BEGIN;
             CREATE TEMP TABLE n AS WITH RECURSIVE n(i) AS
               (SELECT 10000 UNION ALL SELECT i + 1 FROM n WHERE i < 9999 + {n}) SELECT i FROM n;
             INSERT INTO tasks (id, title, serves, status)
               SELECT i, 'Pear ' || i, 'world.md', 'done' FROM n;
             INSERT INTO runs (id, task_id, origin, role, model, plank_set, status, stop, retry_of)
               SELECT i, i, 'waking', 'crew', 'm', '{{}}', 'ended', '{end}', NULL FROM n UNION ALL
               SELECT 90000 + i, i, 'waking', 'crew', 'm', '{{}}', 'ended', '{end}', i FROM n;
             COMMIT;"
        );
        conn.execute_batch(&sql).unwrap();
        db
    }

    #[test]
    fn a_frame_of_a_long_talk_is_no_more_work_than_one_of_a_short_talk() {
        let dir = tempfile::tempdir().unwrap();
        let count = |n: usize| {
            let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
            let mut opts = TuiOptions::new(talk(dir.path(), n), world, Box::new(Quiet));
            opts.motion = false;
            let mut tui = Tui::new(opts).unwrap();
            let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
            let mut frame = |tui: &mut Tui| term.draw(|f| tui.render(f)).map(|_| ()).unwrap();
            let first = looks(|| frame(&mut tui));
            let keys = [KeyCode::PageUp, KeyCode::Up, KeyCode::Char('x')].map(|code| {
                looks(|| {
                    tui.key(KeyEvent::from(code));
                    frame(&mut tui);
                })
            });
            [first, keys[0], keys[1], keys[2]]
        };
        let (short, long) = (count(250), count(1000));
        for (short, long) in short.into_iter().zip(long) {
            assert!(short > 100, "the talk is there: {short}");
            assert!(long <= short + short / 10 + 50, "{short}, {long}");
        }
    }

    #[test]
    fn on_the_way_of_a_jump_the_talk_is_not_laid_out_again() {
        let dir = tempfile::tempdir().unwrap();
        let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        let opts = TuiOptions::new(talk(dir.path(), 100), world, Box::new(Quiet));
        let mut tui = Tui::new(opts).unwrap();
        let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
        let mut frame = |tui: &mut Tui| {
            looks(|| {
                term.draw(|f| tui.render(f)).unwrap();
            })
        };
        let whole = frame(&mut tui);
        tui.key(KeyEvent::from(KeyCode::PageUp));
        let first = frame(&mut tui);
        let next = frame(&mut tui);
        assert!(tui.chat.glides.is_some(), "it is still on its way");
        assert!(
            first > whole / 2 && next < whole / 10,
            "{whole}, {first}, {next}"
        );
        let words = |tui: &mut Tui| {
            let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
            term.draw(|f| tui.render(f)).unwrap();
            term.backend().to_string()
        };
        std::thread::sleep(std::time::Duration::from_millis(250));
        let there = words(&mut tui);
        tui.touch();
        assert_eq!(there, words(&mut tui), "and it ends as if it had been");
    }

    #[test]
    fn what_comes_on_the_way_of_a_jump_is_shown() {
        let dir = tempfile::tempdir().unwrap();
        let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        let opts = TuiOptions::new(talk(dir.path(), 100), world, Box::new(Quiet));
        let mut tui = Tui::new(opts).unwrap();
        let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
        let mut frame = |tui: &mut Tui| {
            term.draw(|f| tui.render(f)).unwrap();
            term.backend().to_string()
        };
        frame(&mut tui);
        tui.key(KeyEvent::from(KeyCode::PageUp));
        frame(&mut tui);
        std::thread::sleep(std::time::Duration::from_millis(250));
        frame(&mut tui);
        tui.key(KeyEvent::from(KeyCode::End));
        frame(&mut tui);
        assert!(tui.chat.glides.is_some(), "it is on its way back");
        tui.hear(Err("no such command".into()));
        tui.touch();
        let seen = frame(&mut tui);
        assert!(seen.contains("no such command"), "{seen}");
    }

    #[test]
    fn a_look_at_the_ledger_costs_little_for_each_message_and_each_run_it_holds() {
        let dir = tempfile::tempdir().unwrap();
        let steps = |n: usize| {
            let mut reader = Reader::new(&talk(dir.path(), n));
            reader.open().unwrap();
            let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let steps = count.clone();
            let note = move || {
                steps.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                false
            };
            reader.conn().unwrap().progress_handler(100, Some(note));
            assert!(reader.poll().is_some());
            count.load(std::sync::atomic::Ordering::Relaxed) * 100
        };
        // of both there are more lines than are shown
        let (one, two) = (steps(250), steps(500));
        let each = two.saturating_sub(one) / 250;
        assert!(
            each <= 1000,
            "{each} steps of SQLite for each: {one}, {two}"
        );
    }

    #[test]
    fn twice_the_tasks_are_no_more_than_about_twice_the_looks() {
        let dir = tempfile::tempdir().unwrap();
        let (mut small, mut large) = (ship(dir.path(), 500), ship(dir.path(), 1000));
        for view in [View::Chat, View::Deck, View::Log, View::World] {
            for code in [KeyCode::Down, KeyCode::Up, KeyCode::Char('x')] {
                let count = |tui: &mut Tui| {
                    let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
                    tui.go(view);
                    looks(|| {
                        tui.key(KeyEvent::from(code));
                        term.draw(|f| tui.render(f)).unwrap();
                    })
                };
                let (one, two) = (count(&mut small), count(&mut large));
                assert!(two <= one * 5 / 2 + 100, "{view:?} {code:?}: {one}, {two}");
                assert!(two <= 100 * 1000, "{view:?} {code:?}: {two} looks");
            }
        }
    }
}
