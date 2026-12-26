//! A key is meant for the screen it was pressed on. What the engine, a crew or another window
//! brings can change what a key would do: a card comes up, a page opens, a sign-in ends. Whoever
//! pressed Enter a moment before, or before they can have seen the change, did not mean that. So
//! the bridge keeps what each key was aimed at, and an Enter that would now decide something else
//! does nothing and says so. An arrow only shows a pick, and may show a new one.
//!
//! Keys that came before a change are carried out before it (they arrive in order). What a person
//! does by themselves changes the aim at once: `→ Enter` pressed in one go picks and decides, but
//! not something that nobody can have seen yet.

use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use theseus_lang::Lang;

use crate::app::{Choice, DeckKey, Listed, Prompt, Tui, View};

/// Nobody answers to something new on the screen sooner than this.
pub(crate) const REACTS: Duration = Duration::from_millis(250);

/// What the keys that decide something would do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Aim {
    view: View,
    /// What the buttons are written in.
    lang: Lang,
    pages: usize,
    prompt: Prompt,
    /// The step of `/models`, and the row under its cursor.
    connect: Option<String>,
    row: Option<DeckKey>,
    /// What is picked: Enter decides it.
    pick: (Option<Choice>, Option<Choice>),
    goal: Option<String>,
    /// What the arrows go through, and what the first one would pick.
    choices: Vec<Choice>,
    arrow: Option<Choice>,
    /// All that this or what is picked is about, where one choice is about several things.
    about: Vec<String>,
}

impl Aim {
    /// `self`, but for what is another in `after` than in `before`.
    fn moved(&mut self, before: &Aim, after: &Aim) {
        macro_rules! each {
            ($($part:ident),*) => {$(
                if before.$part != after.$part {
                    self.$part.clone_from(&after.$part);
                }
            )*};
        }
        each!(
            view, lang, pages, prompt, connect, row, pick, goal, choices, arrow, about
        );
    }
}

/// Something from outside changed the aim.
pub(crate) struct Turned {
    /// The aim people know.
    from: Aim,
    /// What it was after that change. What is another since is their own doing.
    to: Aim,
    /// An arrow went to something they do not know of: Enter does not decide it yet.
    unsure: bool,
    /// A frame was drawn since, and when it was with the terminal.
    drawn: bool,
    shown: Option<Instant>,
}

fn named(row: &Listed) -> String {
    match row {
        Listed::Alias(a) => a.name.clone(),
        Listed::Provider(p) => p.id.clone(),
        Listed::Way(w) => format!("{w:?}"),
        Listed::Model(m) => format!("{}/{}", m.provider, m.id),
        Listed::Answer(answer, _) => (*answer).to_owned(),
    }
}

impl Tui {
    pub(crate) fn aim(&self) -> Aim {
        let choices = self.choices_here();
        let pick = self.picked_here();
        let arrow = match (self.view, choices.is_empty()) {
            _ if self.work_open().is_some() => choices.first().copied(),
            (View::Chat, false) => Some(choices[self.first_choice(&choices)]),
            _ => None,
        };
        let rows = match self.view {
            View::Deck => self.deck_rows(),
            _ => Vec::new(),
        };
        let first_goal = self.first_goal.as_ref();
        let goal = first_goal.map(|f| format!("{:?} {:?} {:?}", f.g.stage, f.g.asking(), f.pick));
        Aim {
            view: self.view,
            lang: self.lang,
            pages: self.pages_open(),
            prompt: self.console.prompt,
            connect: self.connect.is_open().then(|| {
                let listed = self.listed();
                let row = listed.get(self.connect.pick.min(listed.len().saturating_sub(1)));
                let row = row.map(named);
                format!("{:?} {row:?}", std::mem::discriminant(&self.connect.step))
            }),
            row: self
                .deck
                .filter(|k| rows.contains(k))
                .or_else(|| rows.first().copied()),
            pick: (pick, self.answer),
            goal,
            choices,
            arrow,
            about: pick.or(arrow).map_or_else(Vec::new, |c| self.about(c)),
        }
    }

    /// What ← and → go through: on the page of a piece of work, or in the conversation.
    fn choices_here(&self) -> Vec<Choice> {
        match self.work_open() {
            Some(task) => (self.work_choices(task).into_iter())
                .map(|(c, _)| c)
                .collect(),
            None => self.choices(),
        }
    }

    fn picked_here(&self) -> Option<Choice> {
        match self.work_open() {
            Some(task) => self.sessions.get(&task)?.pick,
            None => self.chat.pick,
        }
    }

    fn about(&self, choice: Choice) -> Vec<String> {
        match choice {
            Choice::Parts(task) => self.start_parts(task).into_iter().collect(),
            Choice::Rule(shown, _) => {
                let pages = self.pages_on(shown.of).into_iter();
                pages.map(|s| format!("{} {}", s.page, s.hash)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Takes in something from outside, and notes whether that changed what a key would do.
    pub(crate) fn outside(&mut self, change: impl FnOnce(&mut Tui)) {
        self.they_know();
        let before = self.aim();
        change(self);
        let to = self.aim();
        if to != before {
            // what people know is what was there before the first of several changes
            let (from, unsure) =
                (self.turned.take()).map_or((before, false), |t| (t.from, t.unsure));
            self.turned = Some(Turned {
                from,
                to,
                unsure,
                drawn: false,
                shown: None,
            });
        }
    }

    /// What people did by themselves since something changed from outside they know of.
    fn they_know(&mut self) {
        if let Some(mut t) = self.turned.take() {
            let now = self.aim();
            let (pick, about) = (t.from.pick, t.from.about.clone());
            t.from.moved(&t.to, &now);
            if t.unsure {
                (t.from.pick, t.from.about) = (pick, about);
            }
            t.to = now;
            self.turned = Some(t);
        }
    }

    /// A frame was drawn.
    pub(crate) fn aim_drawn(&mut self) {
        if let Some(t) = &mut self.turned {
            t.drawn = true;
        }
    }

    /// The last frame drawn is with the terminal.
    pub(crate) fn aim_shown(&mut self) {
        self.before_yolo_shown();
        if let Some(t) = self.turned.as_mut().filter(|t| t.drawn) {
            t.shown.get_or_insert_with(Instant::now);
        }
    }

    /// A key that was pressed at `at`. `false`: the operator quit.
    pub(crate) fn key_at(&mut self, k: KeyEvent, at: Instant) -> bool {
        // nor is a key that is held down an answer to words it only just brought up
        let new = self.chat.went_on.is_some_and(|went| at < went + REACTS);
        if k.code == KeyCode::Enter && new && !self.typing() {
            return true;
        }
        self.chat.went_on = None;
        if k.code == KeyCode::Enter && self.too_soon_for_yolo(at) {
            return true;
        }
        let known = |t: &Turned| t.shown.is_some_and(|shown| at >= shown + REACTS);
        if self.turned.as_ref().is_some_and(known) {
            self.turned = None;
        }
        if let Some(t) = &self.turned {
            let (from, now) = (t.from.clone(), self.aim());
            // the question before yolo has an Enter of its own
            let theirs = self.before_yolo.asking.is_none();
            if k.code == KeyCode::Enter && theirs && !self.enter_hits(&from, &now) {
                return self.missed();
            }
        }
        let was = self.picked_here();
        let goes_on = self.key(k);
        let now = self.picked_here();
        if let Some(t) = self.turned.as_mut().filter(|_| now != was) {
            t.unsure = now.is_some_and(|c| {
                // the first arrow went elsewhere than it would have gone
                let astray = was.is_none() && t.from.arrow != now;
                astray || !t.from.choices.contains(&c)
            });
        }
        self.they_know();
        goes_on
    }

    /// Enter does now what it would have done on the screen people know.
    fn enter_hits(&self, from: &Aim, now: &Aim) -> bool {
        let same = |a: &Aim, b: &Aim| {
            (&a.connect, a.prompt, &a.goal) == (&b.connect, b.prompt, &b.goal)
                // with words in the box Enter sends them, whatever else is on the screen
                && (self.typing()
                    || (a.view, a.lang, a.pages, a.row, a.pick, &a.about)
                        == (b.view, b.lang, b.pages, b.row, b.pick, &b.about))
        };
        same(from, now)
    }

    pub(crate) fn missed(&mut self) -> bool {
        self.notice = Some((self.lang.note.changed_now.into(), false));
        self.touch();
        true
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use serde_json::json;
    use theseus_ledger::{
        Attempt, EntryId, EntryKind, Ledger, Mode, NewExecution, NewRun, NewTask, Origin,
        PetitionId, PlankSet, Status, TaskId, TaskStatus,
    };

    use super::*;
    use crate::{Bridge, Reply, TuiOptions};

    /// Notes what was started, and what was said.
    #[derive(Clone, Default)]
    struct Heard(Rc<RefCell<Vec<String>>>, Rc<Cell<Option<Mode>>>);

    impl Bridge for Heard {
        fn submit(&mut self, line: &str) -> Reply {
            self.0.borrow_mut().push(line.to_owned());
            Ok("".into())
        }
        fn decide(&mut self, offer: TaskId, start: bool, _: bool) -> Reply {
            self.0.borrow_mut().push(format!("{start} {offer}"));
            Ok("".into())
        }
        fn answer_petition(&mut self, _: PetitionId, _: &str) -> Reply {
            Ok("".into())
        }
        fn request_correction(&mut self, _: EntryId, _: &str) -> Reply {
            Ok("".into())
        }
        fn mode(&self) -> Option<Mode> {
            self.1.get()
        }
        fn set_mode(&mut self, mode: Mode, _: &str) -> Reply {
            self.1.set(Some(mode));
            Ok(mode.to_string().into())
        }
    }

    struct Ship {
        l: Ledger,
        talk: TaskId,
        tui: Tui,
        heard: Heard,
        term: Terminal<TestBackend>,
        _dir: tempfile::TempDir,
    }

    impl Ship {
        fn new() -> Ship {
            let dir = tempfile::tempdir().unwrap();
            let db = dir.path().join("ledger.sqlite");
            let l = Ledger::open(&db).unwrap();
            let talk = l.open_conversation("Talk", "world.md").unwrap();
            let heard = Heard::default();
            let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
            let mut opts = TuiOptions::new(&db, world, Box::new(heard.clone()));
            opts.motion = false;
            opts.language = theseus_lang::Setting::Auto;
            Ship {
                l,
                talk,
                tui: Tui::new(opts).unwrap(),
                heard,
                term: Terminal::new(TestBackend::new(100, 30)).unwrap(),
                _dir: dir,
            }
        }

        /// Theseus offers `title` in an answer.
        fn offers(&self, title: &str) -> TaskId {
            let l = &self.l;
            let message = l.say(self.talk, "What next?", None).unwrap();
            let run = NewRun {
                task: self.talk,
                origin: Origin::Waking,
                role: "theseus".into(),
                model: "a/b".into(),
                plank_set: PlankSet::default(),
                world: None,
            };
            let run = l.create_reply(message, &run, &Attempt::default()).unwrap();
            let script = NewExecution {
                run_id: None,
                code: "1".into(),
                origin: Origin::Waking,
                plank_set: PlankSet::default(),
                role: "theseus".into(),
                model: None,
            };
            let by = l.create_call_execution(run, "c", &script).unwrap();
            let task = NewTask {
                title: title.into(),
                serves: "world.md".into(),
                status: TaskStatus::Proposed,
                parent: Some(self.talk),
                created_by: Some((by, 1)),
            };
            let task = l.create_task(&task).unwrap();
            l.finish(by, Status::Done, &json!({"completion": {"return": null}}))
                .unwrap();
            let stop = json!({"reason": "stop", "turns": 1});
            l.append_session(run, &[(EntryKind::End, stop)]).unwrap();
            task
        }

        /// The bridge hears of what is new, and shows it.
        fn hears(&mut self) {
            self.tui.outside(Tui::refresh);
            self.shows();
        }

        fn shows(&mut self) {
            self.term.draw(|f| self.tui.render(f)).unwrap();
            self.tui.aim_shown();
        }

        fn press(&mut self, code: KeyCode, at: Instant) {
            assert!(self.tui.key_at(KeyEvent::from(code), at));
        }

        fn heard(&self) -> Vec<String> {
            std::mem::take(&mut self.heard.0.borrow_mut())
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn an_arrow_and_enter_do_not_decide_a_card_that_came_a_moment_before() {
        let mut s = Ship::new();
        s.offers("Mend the sail");
        s.hears();
        // this one was on screen for long
        let read = Instant::now() + ms(1000);
        s.press(KeyCode::Null, read);
        let new = s.offers("Sell the ship");
        s.hears();
        // pressed before anyone can have seen the new one
        let at = Instant::now() + ms(20);
        s.press(KeyCode::Right, at);
        s.press(KeyCode::Enter, at);
        assert_eq!(s.heard(), [""; 0]);

        // whoever had the time to see it means it
        let read = Instant::now() + ms(1000);
        s.press(KeyCode::Enter, read);
        assert_eq!(s.heard(), [format!("true {new}")]);
    }

    /// Enter counts only for words that were on the screen, and with another language there are
    /// others on every button.
    #[test]
    fn a_change_of_language_takes_the_cursor_off_what_was_picked() {
        let mut s = Ship::new();
        let ship = s.offers("Sell the ship");
        s.hears();
        let read = Instant::now() + ms(1000);
        s.press(KeyCode::Null, read);
        s.press(KeyCode::Right, read);
        assert_eq!(s.tui.picked_here(), Some(Choice::Start(ship)));
        s.shows();
        assert!(s.term.backend().to_string().contains(Lang::En.act.start_it));

        // somewhere else they write to Theseus in Korean
        s.tui
            .outside(|tui| tui.hear_writing("먼저 돛을 고쳐 주세요"));
        s.shows();
        let shown = s.term.backend().to_string();
        assert!(shown.contains(Lang::Ko.act.start_it), "{shown}");
        assert!(!shown.contains(Lang::En.act.start_it), "{shown}");
        assert_eq!(s.tui.picked_here(), None);
        s.press(KeyCode::Enter, Instant::now());
        assert_eq!(s.heard(), [""; 0]);

        // read and picked again, it is meant
        let read = Instant::now() + ms(2000);
        s.press(KeyCode::Null, read);
        s.press(KeyCode::Right, read);
        s.press(KeyCode::Enter, read);
        assert_eq!(s.heard(), [format!("true {ship}")]);
    }

    #[test]
    fn a_question_that_comes_up_on_the_page_of_work_is_not_answered_by_keys_pressed_before() {
        let mut s = Ship::new();
        let work = NewTask {
            title: "Mend the sail".into(),
            serves: "world.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        };
        let work = s.l.create_task(&work).unwrap();
        let run = NewRun {
            task: work,
            origin: Origin::Waking,
            role: "shipwright".into(),
            model: "a/b".into(),
            plank_set: PlankSet::default(),
            world: None,
        };
        let run = s.l.create_run(&run).unwrap();
        s.hears();
        s.tui.open_work(work);
        s.shows();
        let read = Instant::now() + ms(1000);
        s.press(KeyCode::Null, read);
        let script = NewExecution {
            run_id: None,
            code: "ask".into(),
            origin: Origin::Waking,
            plank_set: PlankSet::default(),
            role: "shipwright".into(),
            model: None,
        };
        let by = s.l.create_call_execution(run, "c", &script).unwrap();
        let options = ["Burn it".to_owned(), "Keep it".to_owned()];
        s.l.park(by, 1, "What about the old one?", None, &options)
            .unwrap();
        s.hears();
        let reply = s.tui.choices_here()[0];
        assert!(matches!(reply, Choice::Reply(..)), "{reply:?}");
        let at = Instant::now();
        s.press(KeyCode::Right, at);
        assert_eq!(s.tui.picked_here(), Some(reply));
        s.press(KeyCode::Enter, at);
        let said = s.tui.notice.clone().expect("it says why nothing happened");
        assert!(said.0.contains("changed just now"), "{}", said.0);
        assert_eq!(
            s.tui.picked_here(),
            Some(reply),
            "it is still there to decide"
        );
    }

    #[test]
    fn the_first_card_is_not_picked_by_keys_pressed_before_it_was_there() {
        let mut s = Ship::new();
        s.shows();
        s.offers("Sell the ship");
        s.hears();
        let at = Instant::now();
        s.press(KeyCode::Right, at);
        s.press(KeyCode::Enter, at);
        let said = s.tui.notice.clone().expect("it says why nothing happened");
        assert!(said.0.contains("changed just now"), "{}", said.0);
        assert_eq!(s.heard(), [""; 0]);
        // the arrow showed it, and whoever saw that may mean it
        s.shows();
        s.press(KeyCode::Enter, Instant::now() + ms(1000));
        assert_eq!(s.heard().len(), 1);
    }

    #[test]
    fn an_arrow_that_goes_on_to_a_new_card_does_not_decide_it_either() {
        let mut s = Ship::new();
        let old = s.offers("Mend the sail");
        s.hears();
        let read = Instant::now() + ms(1000);
        s.press(KeyCode::Right, read);
        assert_eq!(s.tui.picked_here(), Some(Choice::Start(old)));
        let new = s.offers("Sell the ship");
        s.hears();
        let at = Instant::now();
        while s.tui.picked_here() != Some(Choice::Start(new)) {
            s.press(KeyCode::Right, at);
        }
        s.press(KeyCode::Enter, at);
        assert_eq!(s.heard(), [""; 0]);
        // back at one they know, it counts
        while s.tui.picked_here() != Some(Choice::Start(old)) {
            s.press(KeyCode::Left, at);
        }
        s.press(KeyCode::Enter, at);
        assert_eq!(s.heard(), [format!("true {old}")]);
    }

    #[test]
    fn words_are_sent_whatever_comes_up_meanwhile() {
        let mut s = Ship::new();
        s.shows();
        for c in "hello".chars() {
            s.press(KeyCode::Char(c), Instant::now());
        }
        s.offers("Sell the ship");
        s.hears();
        s.press(KeyCode::Enter, Instant::now());
        assert_eq!(s.heard(), ["hello"]);
    }

    #[test]
    fn a_card_that_is_not_drawn_yet_was_not_seen_however_long_ago_it_came() {
        let mut s = Ship::new();
        s.shows();
        s.offers("Sell the ship");
        s.tui.outside(Tui::refresh);
        let long = Instant::now() + ms(60_000);
        s.press(KeyCode::Right, long);
        s.press(KeyCode::Enter, long);
        assert_eq!(s.heard(), [""; 0]);
        s.shows();
        s.press(KeyCode::Enter, long);
        assert_eq!(s.heard().len(), 1);
    }

    #[test]
    fn an_enter_pressed_before_the_question_was_read_does_not_enter_yolo() {
        let mut s = Ship::new();
        s.heard.1.set(Some(Mode::Auto));
        s.shows();
        let mode = |s: &Ship| s.heard.1.get().unwrap();
        // typed ahead: the question is in no frame yet, however late it is
        let long = Instant::now() + ms(60_000);
        for key in [KeyCode::BackTab, KeyCode::Right, KeyCode::Enter] {
            s.press(key, long);
        }
        assert_eq!(mode(&s), Mode::Auto);
        // it came a moment ago
        s.shows();
        s.press(KeyCode::Enter, Instant::now() + ms(20));
        assert_eq!(mode(&s), Mode::Auto);
        let said = s.tui.notice.clone().expect("it says why nothing happened");
        assert!(said.0.contains("changed just now"), "{}", said.0);
        // the question is still there, and now it was read
        s.press(KeyCode::Enter, Instant::now() + ms(1000));
        assert_eq!(mode(&s), Mode::Yolo);
    }

    #[test]
    fn a_second_enter_on_the_question_sends_no_draft() {
        for lit in [KeyCode::Left, KeyCode::Right] {
            let mut s = Ship::new();
            s.heard.1.set(Some(Mode::Auto));
            s.shows();
            for c in "a draft".chars() {
                s.press(KeyCode::Char(c), Instant::now());
            }
            s.press(KeyCode::BackTab, Instant::now());
            s.press(lit, Instant::now());
            s.shows();
            s.press(KeyCode::Enter, Instant::now() + ms(1000));
            assert!(s.tui.before_yolo.asking.is_none());
            s.shows();
            s.press(KeyCode::Enter, Instant::now() + ms(20));
            assert_eq!(s.heard(), [""; 0]);
            s.press(KeyCode::Enter, Instant::now() + ms(1000));
            assert_eq!(s.heard(), ["a draft"]);
        }
    }

    #[test]
    fn a_card_that_comes_while_the_question_stands_does_not_get_its_enter() {
        let mut s = Ship::new();
        s.heard.1.set(Some(Mode::Auto));
        s.shows();
        s.press(KeyCode::BackTab, Instant::now());
        s.press(KeyCode::Right, Instant::now());
        s.shows();
        s.offers("Sell the ship");
        s.hears();
        s.press(KeyCode::Enter, Instant::now() + ms(1000));
        assert_eq!(s.heard(), [""; 0]);
        assert_eq!(s.heard.1.get(), Some(Mode::Yolo));
    }
}
