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

#[cfg(not(test))]
fn looked_at() {}

#[cfg(test)]
thread_local!(static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

#[cfg(test)]
fn looked_at() {
    LOOKED.set(LOOKED.get() + 1);
}

/// How many rows were looked at while `f` ran.
#[cfg(test)]
pub fn looks(f: impl FnOnce()) -> usize {
    LOOKED.set(0);
    f();
    LOOKED.get()
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    use theseus_ledger::{EntryId, Ledger, PetitionId};

    use super::looks;
    use crate::{Bridge, Reply, Tui, TuiOptions, View};

    struct Quiet;

    impl Bridge for Quiet {
        fn submit(&mut self, _: &str) -> Reply {
            Ok(String::new())
        }
        fn answer_petition(&mut self, _: PetitionId, _: &str) -> Reply {
            Ok(String::new())
        }
        fn request_correction(&mut self, _: EntryId, _: &str) -> Reply {
            Ok(String::new())
        }
    }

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

    #[test]
    fn twice_the_tasks_are_no_more_than_about_twice_the_looks() {
        let dir = tempfile::tempdir().unwrap();
        let (mut small, mut large) = (ship(dir.path(), 500), ship(dir.path(), 1000));
        for view in [View::Chat, View::Thread, View::Deck, View::Log, View::World] {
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
