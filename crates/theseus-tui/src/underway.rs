//! What is under way beside the talk: what waits for the sovereign, the work somebody is on, and
//! what ended. It is put together when a look, the World or the locks bring something new, so that
//! a frame reads a short list and never walks through all work there ever was.

use std::collections::{BTreeMap, BTreeSet};

use theseus_lang::Lang;
use theseus_ledger::{Mode, TaskId, TaskStatus};

use crate::app::{QUIET_SECS, Tui, now};
use crate::reader::{Snapshot, Task};
use crate::sea::Standing;
use crate::ui::md;

/// How many of the pieces of work that ended are kept here besides those that are news.
pub(crate) const ENDED: usize = 3;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Underway {
    /// What waits for the sovereign, the oldest first: questions, then changes to the World.
    pub asks: Vec<Ask>,
    /// The rest of the work that has not ended, under the goals it serves; what serves none last.
    pub goals: Vec<Group>,
    /// What ended, the newest first.
    pub ended: Vec<Over>,
    /// How much Theseus did by itself when this was put together: parts wait by that.
    mode: Option<Mode>,
    /// The language it is told in.
    lang: Lang,
}

/// Something that waits for the sovereign.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Ask {
    /// The question, or the name of the change.
    pub what: String,
    /// The work that asks. `None`: none does.
    pub title: Option<String>,
    /// It is a change to the World, and no question.
    pub change: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Group {
    /// The goal's title. `None`: what is here serves none.
    pub goal: Option<String>,
    pub works: Vec<Work>,
}

/// Work that has not ended and asks nothing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Work {
    /// `None`: a script of its own, or a dream.
    pub task: Option<TaskId>,
    pub title: String,
    pub stands: Standing,
    /// It goes on as soon as there is a place for it.
    pub queued: bool,
    /// What it is at now.
    pub doing: Option<String>,
    /// When its newest try began, and when it last did something (Unix seconds).
    pub since: Option<i64>,
    pub last: Option<i64>,
}

/// How work ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    Done,
    Partial,
    Blocked,
    Stopped,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Over {
    pub task: TaskId,
    pub title: String,
    pub how: How,
    pub at: String,
    /// The sovereign has not seen that it ended.
    pub news: bool,
}

/// How long ago `last` was, if work that did nothing since has gone quiet.
pub(crate) fn silent(last: Option<i64>) -> Option<i64> {
    last.map(|last| now() - last).filter(|s| *s >= QUIET_SECS)
}

impl Work {
    /// Somebody is on it.
    pub fn goes(&self) -> bool {
        matches!(self.stands, Standing::Works | Standing::Stopping)
    }

    /// How long nothing has been heard of it, once that is long.
    pub fn quiet(&self) -> Option<i64> {
        silent(self.last.filter(|_| self.goes()))
    }
}

impl Underway {
    pub fn works(&self) -> impl Iterator<Item = &Work> {
        self.goals.iter().flat_map(|g| &g.works)
    }

    /// Work is open, or it ended and that was not seen yet.
    pub fn is_open(&self) -> bool {
        !self.asks.is_empty()
            || self.works().any(|w| w.task.is_some())
            || self.ended.iter().any(|o| o.news)
    }

    /// The work begun last: of what somebody is on, else of what waits.
    pub fn newest(&self) -> Option<&Work> {
        let all = self.works().filter(|w| w.task.is_some());
        all.max_by_key(|w| (w.goes(), w.since, w.task))
    }

    /// Those that failed and were not seen yet, the newest first.
    pub fn failures(&self) -> impl Iterator<Item = &Over> {
        let failed = |o: &&Over| o.news && o.how == How::Failed;
        self.ended.iter().filter(failed)
    }
}

impl How {
    fn of(task: &Task) -> Option<How> {
        Some(match task.status {
            _ if task.was_stopped() => How::Stopped,
            TaskStatus::Done => How::Done,
            TaskStatus::Partial => How::Partial,
            TaskStatus::Blocked => How::Blocked,
            TaskStatus::Failed => How::Failed,
            _ => return None,
        })
    }
}

/// What had ended before the sovereign last wrote something. Whether an end was seen is nowhere on
/// record, so a bridge that opens goes by this: whoever wrote after it had the talk before them.
/// What ended later is news until it was on the screen, also if it was there before the bridge
/// closed.
pub(crate) fn known(snap: &Snapshot) -> BTreeSet<TaskId> {
    let wrote = snap.wrote.as_deref();
    let ended = snap.ended.iter();
    let before = ended.filter(|e| wrote.is_none_or(|wrote| e.at.as_str() <= wrote));
    before.map(|e| e.task).collect()
}

impl Tui {
    /// Puts together what is under way, if `changed` or something else it hangs on did.
    pub(crate) fn tell_underway(&mut self, changed: bool) {
        let was = (self.underway.mode, self.underway.lang);
        if changed || was != (self.bridge.mode(), self.lang) {
            let now = self.underway_now();
            self.dirty |= now != self.underway;
            self.underway = now;
        }
    }

    /// The sovereign saw that `task` ended: its entry in the talk, or its page.
    pub(crate) fn saw_end(&mut self, task: TaskId) {
        let status = self.snap.task(task).map(|t| t.status);
        if matches!(
            status,
            None | Some(TaskStatus::Active | TaskStatus::Proposed)
        ) {
            return;
        }
        if !self.seen_ends.insert(task) {
            return;
        }
        let mut ended = std::mem::take(&mut self.underway.ended);
        for o in &mut ended {
            o.news &= !self.knows_end(o.task);
        }
        // no more of what was seen than there is of it elsewhere
        let mut seen = 0;
        ended.retain(|o| {
            seen += usize::from(!o.news);
            o.news || seen <= ENDED
        });
        self.underway.ended = ended;
    }

    /// Whoever saw that work ended knows it of its parts too: its report is about them.
    fn knows_end(&self, task: TaskId) -> bool {
        let mut at = Some(task);
        while let Some(id) = at {
            if self.seen_ends.contains(&id) {
                return true;
            }
            let whole = self.snap.task(id).and_then(|t| t.parent);
            at = whole.filter(|p| !self.snap.talks.contains(p));
        }
        false
    }

    fn underway_now(&self) -> Underway {
        Underway {
            asks: self.asks_now(),
            goals: self.goals_now(),
            ended: self.ended_now(),
            mode: self.bridge.mode(),
            lang: self.lang,
        }
    }

    fn asks_now(&self) -> Vec<Ask> {
        let title = |t: TaskId| Some(md::flat(&self.snap.task(t)?.title));
        let questions = self.snap.open_petitions().map(|p| Ask {
            what: md::flat(p.question.is(self.lang)),
            title: self.snap.asked.get(&p.id).and_then(|a| title(a.work?)),
            change: false,
        });
        let changes = self.snap.proposals.iter().filter(|p| !self.writing(p.id));
        let changes = changes.map(|p| Ask {
            what: self.change_name(p.id),
            title: None,
            change: true,
        });
        questions.chain(changes).collect()
    }

    fn goals_now(&self) -> Vec<Group> {
        // of each piece of work the newest try, and when its newest step did something
        let (mut since, mut last) = (BTreeMap::new(), BTreeMap::new());
        for run in &self.snap.runs {
            since.entry(run.task).or_insert(run.started);
        }
        for e in &self.snap.execs {
            if let Some(task) = self.snap.exec_task.get(&e.id) {
                let live = self.live(e).then(|| e.last_call.max(e.started));
                last.entry(*task).or_insert((e.started, live.flatten()));
            }
        }
        let mut goals: Vec<(Option<String>, Vec<Work>)> = Vec::new();
        let mut put =
            |goal: Option<String>, work: Work| match goals.iter_mut().find(|(g, _)| *g == goal) {
                Some((_, works)) => works.push(work),
                None => goals.push((goal, vec![work])),
            };
        for &id in &self.snap.active {
            let (stands, task) = (self.stands(id), self.snap.task(id));
            let Some(task) = task.filter(|_| stands != Standing::Asks) else {
                continue;
            };
            let (began, last) = last.get(&id).copied().unwrap_or_default();
            let work = Work {
                task: Some(id),
                title: md::flat(&task.title),
                stands,
                queued: self.queued(id),
                doing: match stands {
                    Standing::Works => self
                        .doing
                        .get(&id)
                        .map(|(what, _)| what.is(self.lang).to_owned()),
                    Standing::Parts => Some(self.parts_so_far(id)),
                    _ => None,
                },
                since: since.get(&id).copied().flatten().or(began),
                last,
            };
            put(self.goal_above(&task.serves), work);
        }
        for (title, began, last) in self.beside_work() {
            let work = Work {
                task: None,
                title: title.into(),
                stands: Standing::Works,
                queued: false,
                doing: None,
                since: began,
                last,
            };
            put(None, work);
        }
        goals.sort_by_key(|(goal, _)| goal.is_none());
        let titled = |id: String| {
            let page = self.bundle.read(&id);
            page.map_or_else(|| id.clone(), |c| crate::why::title(c).to_owned())
        };
        let group = |(goal, works): (Option<String>, _)| Group {
            goal: goal.map(titled),
            works,
        };
        goals.into_iter().map(group).collect()
    }

    fn ended_now(&self) -> Vec<Over> {
        let mut seen = 0;
        let mut out = Vec::new();
        for e in self.snap.ended.iter().rev() {
            // the new try stands for it
            let task = self.snap.task(e.task);
            let task = task.filter(|t| !self.snap.tried.contains(&t.id));
            let Some((task, how)) = task.and_then(|t| Some((t, How::of(t)?))) else {
                continue;
            };
            // the end of a part is told with that of the whole, unless something is wrong
            let told = task.parent.is_some_and(|p| self.snap.talks.contains(&p));
            let news = (told || how == How::Failed) && !self.knows_end(e.task);
            seen += usize::from(!news);
            if news || seen <= ENDED {
                out.push(Over {
                    task: e.task,
                    title: md::flat(&task.title),
                    how,
                    at: e.at.clone(),
                    news,
                });
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use serde_json::json;
    use theseus_ledger::{
        CallKey, EntryKind, ExecutionId, Grade, Hold, Ledger, NewExecution, NewRun, NewTask,
        Origin, PlankSet, RunId, content_hash,
    };

    use super::*;
    use crate::TuiOptions;
    use crate::table::Quiet;

    /// A ship with two goals and a talk.
    pub(crate) struct Ship {
        dir: tempfile::TempDir,
        pub l: Ledger,
        pub talk: TaskId,
        pub holds: Vec<Hold>,
    }

    impl Ship {
        pub fn new() -> Ship {
            let dir = tempfile::tempdir().unwrap();
            let l = Ledger::open(&dir.path().join("ledger.sqlite")).unwrap();
            let goals = dir.path().join("world/goals");
            std::fs::create_dir_all(&goals).unwrap();
            for (name, title) in [("book", "A book of recipes"), ("links", "No dead links")] {
                let page = format!("---\ntype: Goal\ntitle: {title}\n---\n\nIt holds.\n");
                std::fs::write(goals.join(format!("{name}.md")), page).unwrap();
            }
            let talk = l.open_conversation("Talk", "world.md").unwrap();
            Ship {
                dir,
                l,
                talk,
                holds: Vec::new(),
            }
        }

        /// A question of a crew's.
        pub fn asks(&self, run: RunId, what: &str) {
            let e = self.script(run, what);
            let options = ["Yes".into(), "No".into()];
            self.l.park(e, 1, what, None, &options).unwrap();
        }

        fn db(&self) -> PathBuf {
            self.dir.path().join("ledger.sqlite")
        }

        pub fn bridge(&self) -> Tui {
            self.bridge_of(Quiet)
        }

        pub fn bridge_of(&self, engine: impl crate::Bridge + 'static) -> Tui {
            let world = self.dir.path().join("world");
            let mut opts = TuiOptions::new(self.db(), world, Box::new(engine));
            opts.motion = false;
            Tui::new(opts).unwrap()
        }

        pub fn task(&self, title: &str, goal: &str, whole: Option<TaskId>) -> TaskId {
            let task = NewTask {
                title: title.into(),
                serves: format!("goals/{goal}.md"),
                status: TaskStatus::Active,
                parent: whole,
                created_by: None,
            };
            self.l.create_task(&task).unwrap()
        }

        /// Offered in the talk, and started.
        pub fn offered(&self, title: &str) -> TaskId {
            let task = NewTask {
                title: title.into(),
                serves: "goals/book.md".into(),
                status: TaskStatus::Proposed,
                parent: Some(self.talk),
                created_by: None,
            };
            let task = self.l.create_task(&task).unwrap();
            self.l.decide_offer(task, true).unwrap();
            task
        }

        pub fn begins(&self, task: TaskId) -> RunId {
            let run = NewRun {
                task,
                origin: Origin::Waking,
                role: "scribe".into(),
                model: "a/b".into(),
                plank_set: PlankSet::default(),
                world: None,
            };
            self.l.create_run(&run).unwrap()
        }

        pub fn script(&self, run: RunId, code: &str) -> ExecutionId {
            let script = NewExecution {
                run_id: None,
                code: code.into(),
                origin: Origin::Waking,
                plank_set: PlankSet::default(),
                role: "scribe".into(),
                model: None,
            };
            let call = format!("c{}", code.len());
            self.l.create_call_execution(run, &call, &script).unwrap()
        }

        pub fn holds(&mut self, task: TaskId) {
            let hold = Hold::take(&self.db(), &task).unwrap().unwrap();
            self.holds.push(hold);
        }

        pub fn ends(&self, run: RunId, task: TaskId, how: TaskStatus) {
            let stop = json!({"reason": "stop", "turns": 1});
            let end = [(EntryKind::End, stop)];
            self.l.append_session(run, &end).unwrap();
            self.l.set_task_status(task, how).unwrap();
        }
    }

    fn told(tui: &Tui) -> Vec<(String, Vec<String>)> {
        let goals = tui.underway.goals.iter();
        let titles = |works: &[Work]| works.iter().map(|w| w.title.clone()).collect();
        let goals = goals.map(|g| (g.goal.clone().unwrap_or_default(), titles(&g.works)));
        goals.collect()
    }

    fn ends(tui: &Tui) -> Vec<(&str, How, bool)> {
        let ended = tui.underway.ended.iter();
        ended.map(|o| (o.title.as_str(), o.how, o.news)).collect()
    }

    #[test]
    fn work_stands_under_its_goal_and_what_asks_stands_apart() {
        let mut s = Ship::new();
        let mut tui = s.bridge();
        assert_eq!(tui.underway, Underway::default());
        let pasta = s.task("Write the pasta chapter", "book", None);
        let links = s.task("Mend the links", "links", None);
        s.task("Write the soup chapter", "book", None);
        let run = s.begins(pasta);
        s.asks(run, "Fresh **pasta** too?");
        s.begins(links);
        s.holds(links);
        tui.refresh();
        let one = &tui.underway.asks[..];
        assert!(matches!(one, [a] if a.what == "Fresh pasta too?"
            && a.title.as_deref() == Some("Write the pasta chapter") && !a.change));
        let book = ("A book of recipes", ["Write the soup chapter"]);
        let dead = ("No dead links", ["Mend the links"]);
        let goals = [dead, book].map(|(g, w)| (g.to_owned(), w.map(str::to_owned).to_vec()));
        assert_eq!(told(&tui), goals, "in the order of the work");
        assert_eq!(tui.underway.goals[0].works[0].stands, Standing::Works);
    }

    #[test]
    fn what_work_is_at_is_told_though_nothing_else_changed() {
        let mut s = Ship::new();
        let task = s.task("Mend the links", "links", None);
        let run = s.begins(task);
        let step = s.script(run, "await fs.read(\"a.md\"); await sh(\"make check\")");
        s.holds(task);
        let mut tui = s.bridge();
        let at = |tui: &Tui| tui.underway.goals[0].works[0].doing.clone();
        // the calls of one second, told by nothing but their state
        let call = |seq: u32, name: &str, arg: &str| {
            let args_hash = content_hash(serde_json::to_string(&json!([arg])).unwrap().as_bytes());
            let name = name.into();
            let key = CallKey { name, args_hash };
            s.l.commit_intent(step, seq, &key, Grade::Safe).unwrap();
        };
        call(1, "fs.read", "a.md");
        s.l.commit_done(step, 1, &json!("text")).unwrap();
        tui.refresh();
        assert_eq!(at(&tui), None, "between two calls it is at none");
        let was = tui.snap.clone();
        call(2, "sh", "make check");
        // as if it had begun in the second of the one before
        let conn = rusqlite::Connection::open(s.db()).unwrap();
        conn.execute_batch(
            "DROP TRIGGER IF EXISTS journal_intent_only_completes;
             UPDATE journal SET at = (SELECT at FROM journal WHERE seq = 1) WHERE seq = 2;",
        )
        .unwrap();
        tui.refresh();
        assert_eq!(tui.snap.execs, was.execs, "the steps look the same");
        assert_eq!(at(&tui).as_deref(), Some("Running make check"));
    }

    #[test]
    fn an_end_is_news_until_it_was_seen_and_that_of_a_part_goes_with_the_whole() {
        let s = Ship::new();
        s.l.say(s.talk, "Write the book", None).unwrap();
        let old = s.offered("Write the cover");
        s.ends(s.begins(old), old, TaskStatus::Failed);
        std::thread::sleep(std::time::Duration::from_millis(3));
        s.l.say(s.talk, "Go on with the book", None).unwrap();
        let mut tui = s.bridge();
        assert_eq!(ends(&tui), [("Write the cover", How::Failed, false)]);

        std::thread::sleep(std::time::Duration::from_millis(3));
        let whole = s.offered("Write the chapters");
        let one = s.task("Write the first", "book", Some(whole));
        let two = s.task("Write the second", "book", Some(whole));
        s.ends(s.begins(one), one, TaskStatus::Done);
        s.ends(s.begins(two), two, TaskStatus::Failed);
        std::thread::sleep(std::time::Duration::from_millis(3));
        s.ends(s.begins(whole), whole, TaskStatus::Partial);
        tui.refresh();
        let news = |tui: &Tui| -> Vec<String> {
            let news = ends(tui).into_iter().filter(|(.., news)| *news);
            news.map(|(title, ..)| title.to_owned()).collect()
        };
        assert_eq!(news(&tui), ["Write the chapters", "Write the second"]);
        // a bridge that opens now has not shown them to anybody
        assert_eq!(news(&s.bridge()), news(&tui));
        // and what they wrote after it they wrote below it
        std::thread::sleep(std::time::Duration::from_millis(3));
        s.l.say(s.talk, "Well done", None).unwrap();
        assert_eq!(news(&s.bridge()), [""; 0]);
        assert_eq!(news(&tui).len(), 2, "this one goes by what was seen");
    }
}
