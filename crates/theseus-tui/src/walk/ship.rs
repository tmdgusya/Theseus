//! A ship to walk on: a small World and a ledger that somebody else keeps writing to through the
//! ledger's own API, as crews, other windows and dreams do, and an engine that does what it is
//! asked at once. What it writes may be refused where it makes no sense; that is no fault.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use ratatui::crossterm::event::KeyCode;
use serde_json::json;
use tempfile::TempDir;
use theseus_genesis::{Event, Genesis, STARTER, Store};
use theseus_lang::{Lang, Phrase, Setting};
use theseus_ledger::{
    ActOption, Attempt, Brief, Budgets, CallKey, Cap, Decider, EntryId, EntryKind, ExecutionId,
    Grade, Hold, Inscription, Ledger, MessageId, Mode, ModeChangeId, NewChange, NewExecution,
    NewLogEntry, NewModeChange, NewProposal, NewRun, NewSpend, NewTask, OfferId, Orders, Origin,
    PetitionId, PlankSet, ProposalAuthor, ProposalId, Ref, RunId, Spender, Status, TaskId,
    TaskStatus, Tells, Tokens, VERDICTS, Verdict, Word,
};

use super::{Call, Dice, Ship, Step, Walker, of_both, press, seeds, steps, told};
use crate::app::Tui;
use crate::art::{ColorMode, PALETTES, Renderer};
use crate::{
    Alias, Bridge, Command, Eyes, Fonts, Heard, Hidden, Job, Model, Provider, Question, Reply,
    Roster, Speaking, TuiOptions, WithPictures, roster::Blocked,
};

/// The bridge that answers, as the ledger names it.
const BRIDGE: &str = "this bridge";

/// What people type that leads somewhere, and what looks as if it did.
const LINES: [&str; 48] = [
    "/",
    "/h",
    "/help",
    "/help all",
    "/models",
    "a message /models",
    "/open work",
    "/open goals",
    "/open history",
    "/open knowledge",
    "/open nowhere",
    "/why task/1",
    "/why task/3",
    "/why exec/1",
    "/why petition/1",
    "/why proposal/1",
    "/why offer/1",
    "/why log/1",
    "/why charter",
    "/why nothing",
    "/read charter",
    "/read",
    "/history charter",
    "/changes",
    "/changes task/2",
    "/talk task/2",
    "/proposals",
    "/proposals proposal/2",
    "/new",
    "/stop",
    "/stop task/2",
    "/start task/2",
    "/genesis Sort the notes",
    "/dream now",
    "yes",
    "8",
    "Go ahead",
    "approve",
    "skip",
    "start over",
    "Fix the failing tests",
    "왜 그렇게 했어?",
    "라벨을 다시 붙여줘",
    "what does it touch?",
    "/etc/hosts is stale",
    "/language ko",
    "/language en",
    "/language auto",
];

#[derive(Default)]
pub(super) struct State {
    pub ledger: PathBuf,
    calls: Vec<Call>,
    news: Vec<Reply>,
    speaking: Option<Speaking>,
    mode: Option<Mode>,
    pub roster: Option<Roster>,
    pub blocked: bool,
    heard: Vec<(Job, Heard)>,
    job: Option<Job>,
    fonts: Option<Fonts>,
    at_sea: usize,
    moot: BTreeSet<String>,
    refuses: bool,
    eyes: Option<Eyes>,
    dreaming: Option<bool>,
    no_crew: BTreeMap<TaskId, Phrase>,
    genesis: bool,
    language: Setting,
    no_panel: bool,
}

/// The buttons that have work done once more.
fn again() -> [Phrase; 3] {
    [
        Phrase::of(|l| l.act.try_again),
        Phrase::of(|l| l.act.start_again),
        Phrase::of(|l| l.act.continue_it),
    ]
}

/// The engine: it does at once what it is asked, in the same ledger.
struct Engine(Rc<RefCell<State>>);

impl Engine {
    fn note(&self, call: Call) {
        self.0.borrow_mut().calls.push(call);
    }

    fn hears(&self, words: &str) {
        self.note(Call::Heard(words.to_owned()));
    }

    /// `words` may stand on the button in any language: it is the bridge that speaks one.
    fn decided(&self, what: String, words: &[Phrase]) {
        let said = |w: &Phrase| Lang::ALL.map(|lang| w.is(lang).to_owned());
        let mut words: Vec<_> = words.iter().flat_map(said).collect();
        words.dedup();
        self.note(Call::Decided(what, words));
    }

    fn ledger(&self) -> Result<Ledger, String> {
        Ledger::open(&self.0.borrow().ledger).map_err(|e| e.to_string())
    }

    fn say(&self, words: &str, about: Option<Ref>) -> Reply {
        if self.0.borrow().refuses || self.0.borrow().blocked {
            return Err(of_both("no model can be called now", "지금은 부를 모델이 없어요").into());
        }
        self.hears(words);
        let l = self.ledger()?;
        let talk = talk(&l);
        l.say(talk, words, about).map_err(|e| e.to_string())?;
        Ok("".into())
    }
}

fn talk(l: &Ledger) -> TaskId {
    let open = l.conversation().ok().flatten();
    open.unwrap_or_else(|| {
        l.open_conversation(of_both("Talk", "대화"), "world.md")
            .expect("a new talk")
    })
}

/// Some texts are higher than a window. Which ones takes no dice, so a walk that was written down
/// is still the same.
fn some_long(text: String) -> String {
    match text.len() % 4 {
        0 => (0..40).map(|n| format!("{n} {text}\n")).collect(),
        _ => text,
    }
}

fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Bridge for Engine {
    fn submit(&mut self, line: &str) -> Reply {
        if !crate::is_command(line) {
            return self.say(line, None);
        }
        let l = self.ledger()?;
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        let task = rest.strip_prefix("task/").and_then(|n| n.parse().ok());
        let task = task.map(TaskId);
        match (verb, task) {
            ("/stop", Some(t)) => {
                self.decided(line.into(), &[Phrase::of(|l| l.act.stop_it)]);
                l.stop_task(t).map_err(fail)?;
                l.set_task_status(t, TaskStatus::Failed).map_err(fail)?;
                Ok(of_both("it is stopped", "멈췄어요").into())
            }
            ("/resume", Some(_)) => {
                self.decided(line.into(), &[Phrase::of(|l| l.act.continue_it)]);
                Ok("".into())
            }
            ("/again", Some(t)) => {
                self.decided(line.into(), &again());
                l.try_again(t, false).map_err(fail)?;
                Ok("".into())
            }
            ("/start", Some(t)) if !rest.contains(' ') => {
                self.decided(
                    line.into(),
                    &[
                        Phrase::of(|l| l.act.start_it),
                        Phrase::of(|l| l.parts.start_this),
                    ],
                );
                l.decide_offer(t, true).map_err(fail)?;
                Ok("".into())
            }
            ("/start", None) if rest.contains("task/") => {
                let parts = |n: usize| Phrase::with(|l| l.parts.start(n));
                self.decided(line.into(), &[parts(2), parts(3)]);
                Ok("".into())
            }
            ("/new", _) => {
                self.hears(line);
                l.open_conversation(of_both("Talk", "대화"), "world.md")
                    .map_err(fail)?;
                Ok(of_both(
                    "A new conversation. The last one is kept.",
                    "새 대화예요. 지난 대화는 그대로 있어요.",
                )
                .into())
            }
            ("/language", _) => {
                self.hears(line);
                let set = Setting::ALL.into_iter().find(|s| s.as_str() == rest);
                self.0.borrow_mut().language = set.ok_or("no such language")?;
                Ok("".into())
            }
            ("/genesis", _) if self.0.borrow().genesis && !rest.is_empty() => {
                self.hears(rest);
                self.first_goal(Event::Begun {
                    goal: rest.into(),
                    offer: None,
                    project: None,
                })
            }
            _ => {
                self.hears(line);
                Err(of_both("that is no command here", "그런 명령은 없어요").into())
            }
        }
    }

    fn say_with(&mut self, said: WithPictures) -> Reply {
        self.say(&said.words, said.about)
    }

    fn eyes(&self) -> Option<Eyes> {
        self.0.borrow().eyes.clone()
    }

    fn discuss(&mut self, petition: PetitionId, text: &str) -> Reply {
        self.say(text, Some(Ref::Petition(petition)))
    }

    fn discuss_proposal(&mut self, proposal: ProposalId, text: &str) -> Reply {
        self.say(text, Some(Ref::Proposal(proposal)))
    }

    fn discuss_work(&mut self, work: TaskId, text: &str) -> Reply {
        if !self.ledger()?.takes_words(work).map_err(fail)? {
            return self.say(text, Some(Ref::Task(work)));
        }
        self.hears(text);
        self.ledger()?.say_to(work, text, &[]).map_err(fail)?;
        Ok("".into())
    }

    fn decide(&mut self, offer: TaskId, start: bool, plans: bool) -> Reply {
        let word = match start {
            true => Phrase::of(|l| l.act.start_it),
            false => Phrase::of(|l| l.act.not_yet),
        };
        self.decided(format!("{offer} {start}"), &[word]);
        let l = self.ledger()?;
        match plans {
            true => l.start_with_plans(offer),
            false => l.decide_offer(offer, start),
        }
        .map_err(fail)?;
        Ok("".into())
    }

    fn again(&mut self, work: TaskId, plans: bool) -> Reply {
        self.decided(format!("/again {work}"), &again());
        self.ledger()?.try_again(work, plans).map_err(fail)?;
        Ok("".into())
    }

    fn plans(&self, offer: TaskId) -> bool {
        let role = self.ledger().ok().and_then(|l| l.task(offer).ok()?.role);
        role.as_deref() == Some("navigator")
    }

    fn choose(&mut self, offer: OfferId, option: Option<usize>) -> Reply {
        let l = self.ledger()?;
        let card = l.act_offer(offer).map_err(fail)?;
        let word = match option.map(|n| &card.options[n]) {
            Some(o) => {
                // two buttons with one word on them say what they do
                let same = card.options.iter().filter(|x| x.button == o.button);
                [&o.button, &o.says][usize::from(same.count() > 1)].clone()
            }
            None => Phrase::of(|l| l.card.not_now),
        };
        self.decided(format!("{offer} {option:?}"), &[word]);
        if let Some(n) = option.filter(|n| card.options[*n].tells.is_some()) {
            let told = Phrase::of(|l| l.helm.told);
            let _ = l.pass_on(offer, n, &told).map_err(fail)?;
            return Ok(Phrase::default());
        }
        l.choose_act(offer, option).map_err(fail)?;
        if option.is_some() {
            l.act_came(offer, &Ok(of_both("it is done", "다 했어요").into()))
                .map_err(fail)?;
        }
        Ok("".into())
    }

    fn moot(&self, line: &str) -> Option<Phrase> {
        let moot = self.0.borrow().moot.contains(line);
        moot.then(|| of_both("it is so already", "이미 그래요").into())
    }

    fn speaking(&self) -> Option<Speaking> {
        self.0.borrow().speaking.clone()
    }

    fn hush(&mut self) -> bool {
        self.hears("");
        self.0.borrow_mut().speaking.take().is_some()
    }

    fn commands(&self) -> &'static [Command] {
        &[
            ("/task ", |_| {
                of_both(
                    "Start work on a goal without talking first",
                    "이야기 없이 바로 작업 시작하기",
                )
            }),
            ("/start ", |_| {
                of_both(
                    "Start work that was offered, such as task/3",
                    "제안된 작업 시작하기",
                )
            }),
            ("/stop", |_| {
                of_both(
                    "Stop the answer, or work, such as /stop task/3",
                    "답변이나 작업 멈추기",
                )
            }),
            ("/new", |_| {
                of_both("Begin a new conversation", "새 대화 시작하기")
            }),
            ("/genesis", |_| {
                of_both("Go on with the first goal", "첫 목표 이어서 하기")
            }),
            ("/autonomy", |_| {
                of_both(
                    "Say how much Theseus does by itself",
                    "어디까지 알아서 할지 정하기",
                )
            }),
            ("/budget", |_| {
                of_both(
                    "Show what was spent today, and what may be",
                    "오늘 쓴 양 보기",
                )
            }),
            ("/dream", |_| {
                of_both("Show when it dreams next", "다음에 언제 돌아보는지 보기")
            }),
            ("/dream now", |_| of_both("Dream now", "지금 돌아보기")),
        ]
    }

    fn trace(&mut self, target: &str) -> Option<Reply> {
        target.strip_prefix("procedure/")?;
        Some(Err(of_both("no such plank", "그런 것은 없어요").into()))
    }

    fn answer_petition(&mut self, petition: PetitionId, answer: &str) -> Reply {
        // the words of an answer stand on its button, or were typed and then sent
        let words = [
            answer.into(),
            Phrase::of(|l| l.act.answer_with_this),
            Phrase::of(|l| l.act.approve),
            Phrase::of(|l| l.act.reject),
            Phrase::of(|l| l.act.reject_saying),
        ];
        self.decided(answer.to_owned(), &words);
        let l = self.ledger()?;
        l.answer(petition, answer, &json!(answer)).map_err(fail)?;
        Ok("".into())
    }

    fn decide_proposal(&mut self, proposal: ProposalId, answer: &str) -> Reply {
        let word = match answer {
            "approve" => Phrase::of(|l| l.act.approve),
            "try again" => Phrase::of(|l| l.act.try_again),
            _ => Phrase::of(|l| l.act.reject_it),
        };
        self.decided(answer.to_owned(), &[word]);
        let l = self.ledger()?;
        if let Some(why) = answer.strip_prefix("reject") {
            let why = Some(why.trim()).filter(|w| !w.is_empty());
            l.decide_proposal(proposal, Verdict::Rejected, Decider::Human, why)
                .map_err(fail)?;
            return Ok(of_both("It is rejected. Nothing changed", "거절했어요").into());
        }
        if answer == "approve" {
            l.decide_proposal(proposal, Verdict::Approved, Decider::Human, None)
                .map_err(fail)?;
            if proposal.0 % 2 == 0 {
                let dirty = Inscription::Failed(
                    of_both(
                        "log.md has changes that are not committed",
                        "커밋하지 않은 변경이 있어요",
                    )
                    .into(),
                );
                l.record_inscription(proposal, &dirty).map_err(fail)?;
                return Err(of_both(
                    "it is approved, but not in the World yet",
                    "승인했지만 아직 적지 못했어요",
                )
                .into());
            }
        }
        let commit = "0123456789abcdef".into();
        l.record_inscription(proposal, &Inscription::Begun(Default::default()))
            .map_err(fail)?;
        l.record_inscription(proposal, &Inscription::Applied { commit })
            .map_err(fail)?;
        Ok(of_both("It is approved", "승인했어요").into())
    }

    fn request_correction(&mut self, entry: EntryId, note: &str) -> Reply {
        self.hears(note);
        match entry.0 % 2 {
            0 => Ok(of_both("The herald appends it", "기록에 덧붙일게요").into()),
            _ => Err(of_both(
                "corrections attach to the next watch",
                "다음 기록에 덧붙일게요",
            )
            .into()),
        }
    }

    fn news(&mut self) -> Vec<Reply> {
        std::mem::take(&mut self.0.borrow_mut().news)
    }

    fn mode(&self) -> Option<Mode> {
        self.0.borrow().mode
    }

    fn set_mode(&mut self, mode: Mode, how: &str) -> Reply {
        if mode == Mode::Yolo && how == "Shift+Tab" {
            self.decided("yolo".into(), &[Phrase::of(|l| l.can.autonomy_yolo_button)]);
        }
        self.0.borrow_mut().mode = Some(mode);
        Ok(of_both("That is how it goes on from now", "이제부터 그렇게 할게요").into())
    }

    fn genesis(&mut self) -> Option<Genesis> {
        let state = self.0.borrow();
        let store = state.genesis.then(|| Store::open(&state.ledger).ok())??;
        store.load().ok().flatten()
    }

    fn first_goal(&mut self, event: Event) -> Reply {
        if let Event::Answered {
            text: Some(words), ..
        }
        | Event::Edited { text: words, .. } = &event
        {
            self.hears(words);
        }
        if matches!(event, Event::Agreed { .. }) {
            self.decided("agreed".into(), &[Phrase::of(|l| l.first.agree)]);
        }
        let store = Store::open(&self.0.borrow().ledger).map_err(fail)?;
        store.append(&event).map_err(fail)?;
        Ok("".into())
    }

    fn refused(&self) -> BTreeMap<TaskId, Phrase> {
        self.0.borrow().no_crew.clone()
    }

    fn language(&self) -> Option<Setting> {
        Some(self.0.borrow().language)
    }

    fn dreaming(&self) -> Option<bool> {
        self.0.borrow().dreaming
    }

    fn panel(&self) -> bool {
        !self.0.borrow().no_panel
    }

    fn at_sea(&self) -> usize {
        self.0.borrow().at_sea
    }

    fn fonts(&mut self) -> Option<Fonts> {
        self.0.borrow().fonts.clone()
    }

    fn pick_fonts(&mut self, yes: bool) -> Reply {
        let word = match yes {
            true => of_both("Install them", "설치하기").into(),
            false => Phrase::of(|l| l.card.not_now),
        };
        self.decided(format!("fonts {yes}"), &[word]);
        self.0.borrow_mut().fonts = yes.then(|| {
            Fonts::Busy(of_both("Installing two fonts…", "글꼴 두 개를 설치하고 있어요…").into())
        });
        Ok("".into())
    }

    fn roster(&mut self) -> Option<Arc<Roster>> {
        self.0.borrow_mut().roster.take().map(Arc::new)
    }

    fn heard(&mut self) -> Vec<(Job, Heard)> {
        std::mem::take(&mut self.0.borrow_mut().heard)
    }

    fn sign_in(&mut self, job: Job, _provider: &str) {
        self.0.borrow_mut().job = Some(job);
    }

    fn store_key(&mut self, job: Job, _: &str, _: Hidden, _: Vec<(String, String)>) {
        self.0.borrow_mut().job = Some(job);
    }

    fn cancel(&mut self, _job: Job) {
        self.0.borrow_mut().job = None;
    }

    fn set_alias(&mut self, _alias: &str, model: &str) -> Reply {
        if model.starts_with("gone/") {
            return Err(of_both("Gone has no key", "키가 없어요").into());
        }
        let mut state = self.0.borrow_mut();
        state.blocked = false;
        state.roster = Some(roster(&mut Dice::new(1), false));
        Ok(of_both("It is set", "바꿨어요").into())
    }
}

pub(super) fn roster(dice: &mut Dice, blocked: bool) -> Roster {
    let provider = |id: &str, name: &str, ready, key, sign_in| Provider {
        id: id.into(),
        name: name.into(),
        ready,
        standing: if ready {
            of_both("ready · env", "준비됨")
        } else {
            of_both("no key", "키 없음")
        }
        .into(),
        key,
        sign_in,
        settings: match id {
            "cloud" => vec!["CLOUD_ACCOUNT".into(), "CLOUD_REGION".into()],
            _ => Vec::new(),
        },
    };
    let local = dice.one_in(2);
    let mut providers = vec![
        provider("gone", of_both("Gone", "모델 상점"), true, true, false),
        provider("hangul", "한글 모델 상점", true, true, false),
        provider(
            "local",
            of_both("On this machine", "이 컴퓨터"),
            local,
            false,
            false,
        ),
        provider("both", of_both("Both", "둘 다"), false, true, true),
        provider("cloud", of_both("Cloud", "구름"), false, true, false),
        provider("plan", of_both("Plan", "요금제"), false, false, true),
    ];
    // those that can be called come first
    providers.sort_by_key(|p| !p.ready);
    let model = |provider: &str, id: String| Model {
        provider: provider.into(),
        name: id.to_uppercase(),
        id,
        context_window: 200_000,
        price: Some((4.0, 20.0)),
    };
    let mut models: Vec<Model> = (0..30)
        .map(|n| model("hangul", format!("깊은-생각-모델-{n}-미리보기")))
        .collect();
    for of in ["gone", "local", "cloud", "both", "plan"] {
        models.extend((0..3).map(|n| model(of, format!("m-{n}"))));
    }
    let alias = |name: &str| Alias {
        name: name.into(),
        model: (!blocked).then(|| "hangul/깊은-생각-모델-1-미리보기".into()),
        trouble: blocked.then(|| of_both("no model", "모델 없음").into()),
    };
    let unread = dice.one_in(12);
    Roster {
        aliases: vec![alias("deep"), alias("fast")],
        providers,
        models,
        only: None,
        blocked: (blocked || unread).then(|| Blocked {
            why: of_both(
                "No model can answer. /models connects one",
                "답할 모델이 없어요. /models로 연결하세요",
            )
            .into(),
            unset: !unread,
        }),
        unread: unread.then(|| {
            of_both(
                "models.toml, line 3: expected `=`, found `한글`",
                "셋째 줄을 읽지 못했어요",
            )
            .into()
        }),
    }
}

/// The rest of the ship: whoever else writes to the ledger and to the World.
pub(super) struct Crew {
    pub state: Rc<RefCell<State>>,
    pub l: Ledger,
    pub world: PathBuf,
    holds: BTreeMap<TaskId, Hold>,
    /// The standing order of yolo.
    order: ModeChangeId,
    seq: u32,
    _dir: TempDir,
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

fn page(ty: &str, title: &str, more: &str, body: &str) -> String {
    let title = json!(title);
    format!("---\ntype: {ty}\ntitle: {title}\nstatus: stable\n{more}---\n\n{body}\n")
}

/// Pages of a World: where, and what.
fn pages(dice: &mut Dice) -> (String, String) {
    let goals = ["epoch", "voyage", "salon", "far"];
    let goal = *dice.pick(&goals);
    let (title, body) = (dice.title(), dice.text());
    match dice.below(4) {
        0 => {
            let up = *dice.pick(&["../world.md", "epoch.md", "voyage.md", "gone.md"]);
            let more = format!(
                "description: {}\ntheseus:\n  horizon: voyage\n  relations:\n    - {{rel: part_of, to: {up}}}\n",
                json!(body.lines().next().unwrap_or(""))
            );
            (
                format!("goals/{goal}.md"),
                page("Goal", &title, &more, &body),
            )
        }
        1 => (
            format!("notes/{}.md", dice.below(4)),
            page("Note", &title, "", &body),
        ),
        2 => {
            let kind = dice.pick(&["Decision", "이름", "Principle"]);
            (
                format!("decisions/{}.md", dice.below(3)),
                page(kind, &title, "", &body),
            )
        }
        // what the parser says of it is in its own words
        _ if super::in_korean() => ("notes/0.md".into(), page("Note", &title, "", &body)),
        _ => (
            format!("notes/broken-{}.md", dice.below(2)),
            format!("---\ntype: [\n---\n{body}"),
        ),
    }
}

impl Crew {
    fn speak(&self, set: Setting) {
        self.state.borrow_mut().language = set;
    }

    pub fn script(&self, dice: &mut Dice, dream: bool) -> NewExecution {
        NewExecution {
            run_id: None,
            code: dice.text(),
            origin: if dream { Origin::Dream } else { Origin::Waking },
            plank_set: PlankSet::default(),
            role: (*dice.pick(&["crew", "navigator", "항해사", "theseus"])).into(),
            model: Some("deep".into()),
        }
    }

    pub fn orders(&self, task: TaskId, role: &str) -> NewRun {
        NewRun {
            task,
            origin: Origin::Waking,
            role: role.into(),
            model: "deep".into(),
            plank_set: PlankSet::default(),
            world: None,
        }
    }

    fn seq(&mut self) -> u32 {
        self.seq += 1;
        self.seq
    }

    /// A run of the newest answer that is still being given, or a new one.
    pub fn answering(&self) -> Option<(MessageId, RunId)> {
        let talk = self.l.conversation().ok()??;
        let open = self.l.open_runs().ok()?;
        for run in open {
            if self.l.run(run).ok()?.task == talk {
                return Some((self.l.message_of(run).ok()??.id, run));
            }
        }
        let waits = self.l.waiting_message(talk).ok()??;
        let run = self.orders(talk, "theseus");
        let run = self.l.create_reply(waits.id, &run, &Attempt::default());
        let run = run.ok()?;
        let _ = self.l.record_answerer(run, Some(BRIDGE));
        Some((waits.id, run))
    }

    pub fn said(&self, run: RunId, text: &str) {
        let body = json!({ "role": "assistant", "content": [{ "type": "text", "text": text }] });
        let _ = self.l.append_session(run, &[(EntryKind::Message, body)]);
    }

    pub fn step(&mut self, dice: &mut Dice, run: RunId) -> Option<ExecutionId> {
        let call = format!("c{}", self.seq());
        let script = self.script(dice, false);
        self.l.create_call_execution(run, &call, &script).ok()
    }

    /// Theseus answers: words, work, cards, a change, an end.
    fn answer(&mut self, dice: &mut Dice) -> Option<()> {
        let (message, run) = self.answering()?;
        match dice.below(9) {
            0 | 1 => self.said(run, &dice.text()),
            2 | 3 => {
                let e = self.step(dice, run)?;
                let talk = self.l.conversation().ok()??;
                let new = NewTask {
                    title: dice.title(),
                    serves: (*dice.pick(&["goals/voyage.md", "goals/gone.md", "world.md"])).into(),
                    status: TaskStatus::Proposed,
                    parent: Some(talk),
                    created_by: Some((e, 1)),
                };
                let before = self.l.offers(message).ok()?;
                let orders = Orders {
                    role: Some((*dice.pick(&["crew", "navigator"])).into()),
                    after: before
                        .first()
                        .map(|t| t.id)
                        .filter(|_| dice.one_in(5))
                        .into_iter()
                        .collect(),
                    brief: Brief {
                        said: Vec::new(),
                        added: (0..dice.below(3)).map(|_| dice.title()).collect(),
                    },
                    replaces: before
                        .last()
                        .map(|t| t.id)
                        .filter(|_| dice.one_in(6))
                        .into_iter()
                        .collect(),
                };
                self.l.create_task_with(&new, &orders).ok()?;
            }
            4 | 5 => {
                let e = self.step(dice, run)?;
                let lines = [
                    "/dream now",
                    "/budget",
                    "/open work",
                    "/open history",
                    "/models",
                ];
                let look = dice.one_in(4);
                let mut options: Vec<ActOption> = (0..=dice.below(4))
                    .map(|_| ActOption {
                        name: "dream.now".into(),
                        line: (*dice.pick(&lines[if look { 2..5 } else { 0..2 }])).into(),
                        button: dice.title().into(),
                        says: dice.title().into(),
                        note: some_long(dice.text()).into(),
                        look,
                        keeps: None,
                        tells: None,
                    })
                    .collect();
                // some pass something on to a crew; which ones takes no dice either
                let active = self.l.tasks(TaskStatus::Active).unwrap_or_default();
                let crew = active.iter().rev().find(|t| t.id != talk(&self.l));
                if let Some(t) = crew.filter(|_| !look && options.len() == 1) {
                    let o = &mut options[0];
                    let says = o.says.en().to_owned();
                    let added = vec![some_long(says.clone())];
                    (o.name, o.line) = ("tell".into(), format!("/tell {} {says}", t.id));
                    o.says = Phrase::of(|l| l.can.crew_of(&t.title));
                    let said = Vec::new();
                    let brief = Brief { said, added };
                    o.tells = Some(Tells { task: t.id, brief });
                }
                self.l.offer_acts(e, 1, &options).ok()?;
            }
            6 => {
                let e = self.step(dice, run)?;
                self.propose(dice, e)?;
            }
            _ => {
                let stop = match dice.below(6) {
                    0 => json!({ "reason": "aborted" }),
                    1 => {
                        json!({ "reason": "error", "error": { "kind": "http", "status": 529, "message": dice.text() } })
                    }
                    2 => json!({ "reason": "budget", "turns": 3 }),
                    _ => json!({ "reason": "stop" }),
                };
                self.l.append_session(run, &[(EntryKind::End, stop)]).ok()?;
                self.state.borrow_mut().speaking = None;
                // yolo starts what the answer offered
                if dice.one_in(3) {
                    let covered = self.l.covered_offers(self.order).ok()?;
                    for task in covered {
                        let _ = self.l.start_by_order(task, self.order);
                    }
                }
            }
        }
        Some(())
    }

    fn propose(&mut self, dice: &mut Dice, execution: ExecutionId) -> Option<()> {
        let (target, text) = match dice.below(3) {
            0 => (
                "goals/voyage.md".to_owned(),
                page("Goal", &dice.title(), "", &dice.text()),
            ),
            1 => (
                "notes/charter.md".to_owned(),
                page("Note", &dice.title(), "", &dice.text()),
            ),
            _ => pages(dice),
        };
        let old = std::fs::read_to_string(self.world.join(&target)).ok();
        let op = if old.is_some() { "update" } else { "create" };
        let seq = self.seq();
        self.l
            .record_proposal(&NewProposal {
                execution,
                seq,
                change: json!({ "op": op, "id": target, "text": text }),
                target,
                rationale: dice.text(),
                sovereign: dice.one_in(3),
                author: ProposalAuthor::Crew,
                base: old,
            })
            .ok()?;
        Some(())
    }

    /// A crew: it begins, works, asks, changes files, ends, or is cut off.
    fn crew(&mut self, dice: &mut Dice) -> Option<()> {
        let mut active = self.l.tasks(TaskStatus::Active).ok()?;
        active.retain(|t| !self.l.is_conversation(t.id).unwrap_or(true));
        if active.is_empty() || dice.one_in(6) {
            let mut offered = self.l.tasks(TaskStatus::Proposed).ok()?;
            offered.retain(|t| !self.l.is_conversation(t.id).unwrap_or(true));
            if offered.is_empty() {
                let talk = talk(&self.l);
                self.l
                    .order_task(talk, &dice.title(), "goals/voyage.md", "crew")
                    .ok()?;
            } else {
                self.l
                    .decide_offer(dice.pick(&offered).id, !dice.one_in(4))
                    .ok()?;
            }
            return Some(());
        }
        let task = dice.pick(&active).id;
        let open = self.l.open_runs().ok()?;
        let run = open
            .into_iter()
            .find(|r| self.l.run(*r).is_ok_and(|r| r.task == task));
        let Some(run) = run else {
            if let Ok(Ok(hold)) = Hold::try_take(&self.state.borrow().ledger, &task) {
                self.holds.insert(task, hold);
            }
            self.l.create_run(&self.orders(task, "crew")).ok()?;
            return Some(());
        };
        match dice.below(10) {
            9 => {
                // it hears what was said to it
                let told = |_: &[Word]| {
                    let text = dice.text();
                    json!({ "role": "user", "content": [{ "type": "text", "text": text }] })
                };
                self.l.append_session_heard(run, &[], None, told).ok()?;
            }
            0 | 1 => {
                let e = self.step(dice, run)?;
                if dice.one_in(2) {
                    let (path, text) = (dice.title(), dice.text());
                    let key = CallKey {
                        name: "fs.write".into(),
                        args_hash: String::new(),
                    };
                    self.l.commit_intent(e, 1, &key, Grade::Safe).ok()?;
                    let change = NewChange {
                        path: &path,
                        new: dice.one_in(2),
                        was: Some(b"was\n"),
                        becomes: &text,
                        left_out: None,
                    };
                    let _ = self.l.record_change(e, 1, &change);
                    self.l.commit_done(e, 1, &json!({ "ok": null })).ok()?;
                }
                if dice.one_in(2) {
                    let done = json!({ "completion": { "return": dice.title() } });
                    self.l.finish(e, Status::Done, &done).ok()?;
                }
            }
            2 | 3 => {
                let e = self.step(dice, run)?;
                let options: Vec<String> = match dice.below(4) {
                    0 => VERDICTS.map(str::to_owned).into(),
                    1 => Vec::new(),
                    _ => (0..dice.below(6)).map(|_| dice.title()).collect(),
                };
                self.l.park(e, 1, dice.text(), None, &options).ok()?;
            }
            4 => {
                self.holds.remove(&task);
            }
            5 => {
                // it splits the work
                let e = self.step(dice, run)?;
                let part = NewTask {
                    title: dice.title(),
                    serves: "goals/far.md".into(),
                    status: TaskStatus::Proposed,
                    parent: Some(task),
                    created_by: Some((e, 1)),
                };
                self.l.create_task(&part).ok()?;
            }
            _ => {
                let ends = [
                    (TaskStatus::Done, "done"),
                    (TaskStatus::Failed, "failed"),
                    (TaskStatus::Partial, "partial"),
                    (TaskStatus::Blocked, "blocked"),
                ];
                let (status, word) = *dice.pick(&ends);
                let report = json!({ "status": word, "summary": dice.text() });
                let stop =
                    json!({ "reason": "concluded", "call": "c", "value": { "report": report } });
                self.l.append_session(run, &[(EntryKind::End, stop)]).ok()?;
                self.l.set_task_status(task, status).ok()?;
                self.holds.remove(&task);
            }
        }
        Some(())
    }

    /// Another window decides something.
    fn elsewhere(&mut self, dice: &mut Dice) -> Option<()> {
        match dice.below(5) {
            0 | 1 => {
                let open = self.l.open_petitions().ok()?;
                let p = open.get(dice.below(open.len()))?;
                let words = dice.title();
                self.l.answer(p.id, &words, &json!(words)).ok()?;
            }
            2 => {
                let open = self.l.proposals().ok()?;
                let p = open.iter().find(|p| p.waits())?;
                let verdict = *dice.pick(&[Verdict::Approved, Verdict::Rejected]);
                self.l
                    .decide_proposal(p.id, verdict, Decider::Human, None)
                    .ok()?;
            }
            3 => {
                self.l
                    .open_conversation(of_both("Talk", "대화"), "world.md")
                    .ok()?;
            }
            _ => {
                let talk = talk(&self.l);
                self.l.say(talk, &dice.text(), None).ok()?;
            }
        }
        Some(())
    }

    /// The logbook and the dreams.
    fn herald(&mut self, dice: &mut Dice) -> Option<()> {
        let dream = dice.one_in(2);
        let e = self.l.create_execution(&self.script(dice, dream)).ok()?;
        let entries = self.l.logbook(None).ok()?;
        let old = entries.last().map(|e| e.id).filter(|_| dice.one_in(4));
        let mut cites = vec![Ref::Exec(e)];
        // a dream cites all that it read
        let more = if dice.one_in(4) { 60 } else { 4 };
        cites.extend(
            (0..dice.below(more)).map(|_| Ref::Exec(ExecutionId(1 + dice.below(9) as i64))),
        );
        self.l
            .append_log(&NewLogEntry {
                execution: e,
                seq: 1,
                watch: if dream { "night" } else { "day" }.into(),
                kind: "event".into(),
                text: match dream {
                    true => Phrase::of(|l| l.night.asleep(3)),
                    false => dice.text().into(),
                },
                template: None,
                cites,
                signer: format!("{} (deep)", dice.title()),
                dream,
                corrects: old,
            })
            .ok()?;
        if dice.one_in(2) {
            let failed = json!({ "completion": { "report": { "status": "failed", "summary": dice.text() } } });
            self.l.finish(e, Status::Failed, &failed).ok()?;
        }
        Some(())
    }

    fn spend(&mut self, dice: &mut Dice) -> Option<()> {
        let cap = |dice: &mut Dice| Cap {
            tokens: dice.one_in(2).then(|| dice.below(200_000) as u64),
            cost: dice.one_in(3).then(|| dice.below(100) as f64 / 7.0),
        };
        let budgets = Budgets {
            daily: cap(dice),
            ..Budgets::default()
        };
        self.l.set_budgets(&budgets, "somebody").ok()?;
        let run = *self.l.open_runs().ok()?.first()?;
        let turn = self.seq();
        self.l
            .record_spend(&NewSpend {
                by: Spender::Turn { run, turn },
                model: "deep".into(),
                tokens: Tokens {
                    input: dice.below(1 << 20) as u64,
                    output: dice.below(9000) as u64,
                    ..Tokens::default()
                },
                cost: Some(0.1),
            })
            .ok()?;
        Some(())
    }

    /// Somebody edits the World by hand.
    fn edit(&mut self, dice: &mut Dice) {
        match dice.below(8) {
            0 => {
                let _ = std::fs::remove_dir_all(self.world.join("goals"));
            }
            1 => write(&self.world, "world.md", "---\ntype: [\n"),
            2 => {
                let vision = json!(dice.title());
                let more = format!("theseus:\n  vision: {vision}\n");
                write(
                    &self.world,
                    "world.md",
                    &page("World", &dice.title(), &more, ""),
                );
            }
            _ => {
                let (path, text) = pages(dice);
                write(&self.world, &path, &text);
            }
        }
    }

    /// What the engine says by itself.
    fn engine(&mut self, dice: &mut Dice) {
        let mut state = self.state.borrow_mut();
        match dice.below(14) {
            0 | 1 => {
                state.speaking = Some(Speaking {
                    text: dice.text(),
                    looking: dice.one_in(3),
                });
            }
            2 => state.speaking = None,
            3 => {
                let said = dice.text();
                state.news.push(if dice.one_in(3) {
                    Err(said.into())
                } else {
                    Ok(said.into())
                });
            }
            4 => state.mode = Some(*dice.pick(&Mode::ALL)),
            5 | 6 => {
                state.blocked = dice.one_in(3);
                state.roster = Some(roster(dice, state.blocked));
            }
            7 => {
                let text = dice.title();
                state.fonts = match dice.below(4) {
                    0 => Some(Fonts::Offer {
                        short: of_both("Some letters have no font", "글꼴이 없는 글자가 있어요")
                            .into(),
                        text: text.into(),
                        yes: of_both("Install them", "설치하기").into(),
                    }),
                    1 => Some(Fonts::Card {
                        text: text.into(),
                        more: dice.text().into(),
                        yes: of_both("Install them", "설치하기").into(),
                    }),
                    2 => Some(Fonts::Over(Err(text.into()))),
                    _ => None,
                };
            }
            8 => state.at_sea = dice.below(3),
            9 => {
                state.moot = ["/dream now", "/budget"].map(str::to_owned).into();
                if dice.one_in(2) {
                    state.moot.clear();
                }
            }
            10 => state.refuses = dice.one_in(3),
            12 => state.no_panel = dice.one_in(2),
            11 => state.dreaming = *dice.pick(&[None, Some(true), Some(false)]),
            _ => {
                let Some(job) = state.job else { return };
                let heard = match dice.below(7) {
                    0 => Heard::Open {
                        url: format!("https://example.invalid/{}", "a".repeat(dice.below(300))),
                    },
                    1 => Heard::Code {
                        url: "https://example.invalid/device".into(),
                        code: "ABCD-1234".into(),
                    },
                    2 => Heard::Notice(dice.text().into()),
                    3 => Heard::Asked(Question {
                        message: dice.text().into(),
                        options: (0..dice.below(4))
                            .map(|n| (n.to_string(), dice.title().into()))
                            .collect(),
                        secret: dice.one_in(2),
                    }),
                    4 => Heard::SignInEnded(Err(dice.text().into())),
                    5 => Heard::SignInEnded(Ok(())),
                    _ => Heard::KeyStored(if dice.one_in(2) {
                        Ok(())
                    } else {
                        Err(dice.text().into())
                    }),
                };
                state.heard.push((job, heard));
            }
        }
    }
}

impl Ship for Crew {
    fn stir(&mut self, roll: u64) {
        let dice = &mut Dice::new(roll);
        match dice.below(24) {
            0..=6 => {
                self.answer(dice);
            }
            7..=12 => {
                self.crew(dice);
            }
            13 | 14 => {
                self.elsewhere(dice);
            }
            15 => {
                self.herald(dice);
            }
            16 => {
                self.spend(dice);
            }
            17 => self.edit(dice),
            18 => {
                let e = self.script(dice, false);
                if let Ok(e) = self.l.create_execution(&e) {
                    self.propose(dice, e);
                }
            }
            _ => self.engine(dice),
        }
    }

    fn calls(&mut self) -> Vec<Call> {
        std::mem::take(&mut self.state.borrow_mut().calls)
    }
}

/// The bridge on a ship of its own: by `seed` one where nothing was written yet, one at rest or
/// one in the middle of things.
pub(super) fn boarded(seed: u64) -> Walker<Crew> {
    let dice = &mut Dice::new(seed ^ 0xb0a7);
    let blank = dice.one_in(4);
    let (mut crew, mut opts) = moored(dice, blank);
    if blank && dice.one_in(3) {
        // not even its first page
        std::fs::remove_dir_all(&crew.world).expect("the World goes");
    }
    if !blank && dice.one_in(2) {
        (0..dice.below(40)).for_each(|_| crew.stir(dice.roll()));
        crew.calls();
    }
    // of its own dice, so that a walk that was written down is still the same
    crew.speak(match super::in_korean() {
        true => Setting::Always(Lang::Ko),
        false => *Dice::new(seed ^ 0x1a46).pick(&Setting::ALL),
    });
    opts.motion = dice.one_in(6);
    opts.renderer = *dice.pick(&[
        Renderer::Braille,
        Renderer::Block,
        Renderer::Ascii,
        Renderer::Silhouette,
    ]);
    opts.palette = *dice.pick(&PALETTES);
    opts.color = Some(*dice.pick(&[ColorMode::TrueColor, ColorMode::Ansi256]));
    opts.project = dice.one_in(3).then(|| dice.title());
    Walker::new(Tui::new(opts).expect("a bridge"), crew)
}

/// A ship where nothing happened yet, with a World of its own or (`blank`) without one.
pub(super) fn moored(dice: &mut Dice, blank: bool) -> (Crew, TuiOptions) {
    let dir = tempfile::tempdir().expect("a folder");
    let (world, ledger) = (
        dir.path().join(of_both("world", "노트")),
        dir.path().join("ledger.db"),
    );
    if blank && super::in_korean() {
        write(
            &world,
            "world.md",
            &page("World", "새 노트", "", "# 새 노트"),
        );
    } else if blank {
        write(&world, "world.md", STARTER);
    } else {
        write(
            &world,
            "world.md",
            &page(
                "World",
                of_both("Notes", "노트"),
                of_both(
                    "theseus:\n  vision: Keep the notes tidy.\n",
                    "theseus:\n  vision: 노트를 잘 정리해 두기\n",
                ),
                of_both("# Notes", "# 노트"),
            ),
        );
        let goal = |horizon: &str, up: &str| {
            format!(
                "theseus:\n  horizon: {horizon}\n  relations:\n    - {{rel: part_of, to: {up}}}\n"
            )
        };
        for (path, text) in [
            (
                "goals/epoch.md",
                page(
                    "Goal",
                    of_both("Trustworthy notes", "믿을 수 있는 노트"),
                    &goal("epoch", "../world.md"),
                    of_both("Notes anyone can trust.", "누구나 믿을 수 있는 노트예요."),
                ),
            ),
            (
                "goals/voyage.md",
                page(
                    "Goal",
                    of_both("Every note has a date", "모든 노트에 날짜 쓰기"),
                    &goal("voyage", "epoch.md"),
                    &dice.text(),
                ),
            ),
            (
                "notes/charter.md",
                page(
                    "Principle",
                    of_both("The Charter — six articles", "지킬 것 여섯 가지"),
                    "",
                    &dice.text(),
                ),
            ),
        ] {
            write(&world, path, &text);
        }
        for _ in 0..dice.below(8) {
            let (path, text) = pages(dice);
            write(&world, &path, &text);
        }
    }
    let l = Ledger::open(&ledger).expect("a ledger");
    let blocked = dice.one_in(4);
    let state = Rc::new(RefCell::new(State {
        ledger: ledger.clone(),
        genesis: blank,
        blocked,
        roster: (!dice.one_in(4)).then(|| roster(dice, blocked)),
        mode: (!dice.one_in(5)).then(|| *dice.pick(&Mode::ALL)),
        ..State::default()
    }));
    let mut opts = TuiOptions::new(&ledger, &world, Box::new(Engine(state.clone())));
    opts.motion = false;
    // it looks when it is told to
    opts.poll = std::time::Duration::from_secs(3600);
    let yolo = NewModeChange {
        session: None,
        was: None,
        mode: Mode::Yolo,
        how: "Shift+Tab".into(),
        at: "2026-12-25T10:30:00.000Z".into(),
    };
    let order = l.record_mode_in(Some(BRIDGE), &yolo);
    let crew = Crew {
        state,
        order: order.expect("a standing order"),
        l,
        world,
        holds: BTreeMap::new(),
        seq: 10,
        _dir: dir,
    };
    (crew, opts)
}

fn number(name: &str, or: u64) -> u64 {
    std::env::var(name).map_or(or, |n| n.parse().expect(name))
}

/// `WALK_FROM`, `WALK_SEEDS` and `WALK_STEPS` make it another walk, and a longer one.
#[test]
fn whatever_happens_some_things_always_hold() {
    let from = number("WALK_FROM", 1);
    let many = number("WALK_SEEDS", 6);
    let length = number("WALK_STEPS", 40) as usize;
    let taken = seeds(from..from + many, length, &LINES, &boarded);
    println!("{taken} steps of {many} walks");
}

/// What stands there in no other language is what the bridge says.
#[test]
fn a_korean_bridge_says_nothing_in_english() {
    const LINES: [&str; 24] = [
        "/",
        "/help",
        "/help all",
        "/models",
        "/open work",
        "/open goals",
        "/open rules",
        "/open history",
        "/open knowledge",
        "/open 없는곳",
        "/why task/1",
        "/why exec/1",
        "/why petition/1",
        "/why proposal/1",
        "/why offer/1",
        "/why log/1",
        "/why 없는것",
        "/changes",
        "/changes task/2",
        "/proposals",
        "/new",
        "/genesis 노트를 정리해 주세요",
        "왜 그렇게 했어요?",
        "네",
    ];
    super::write_korean();
    let from = number("WALK_FROM", 1);
    let many = number("WALK_SEEDS", 6);
    let length = number("WALK_STEPS", 40) as usize;
    seeds(from..from + many, length, &LINES, &boarded);
}

/// From card to card on small windows, and Enter on each: a walk at random seldom gets there. That
/// the words were on the screen is checked with every step.
#[test]
fn cards_that_come_are_read_before_they_are_picked() {
    let answers = |dice: &mut Dice| loop {
        let roll = dice.roll();
        if Dice::new(roll).below(24) <= 6 {
            return Step::Ship(roll);
        }
    };
    let from = number("WALK_FROM", 1);
    for seed in from..from + number("WALK_SEEDS", 4) {
        let dice = &mut Dice::new(seed);
        let mut steps = Vec::new();
        for _ in 0..12 {
            let (w, h) = *dice.pick(&[(80, 24), (100, 12), (56, 14), (60, 19)]);
            steps.extend([Step::Size(w, h), Step::Type("What next?".into())]);
            steps.push(press(KeyCode::Enter));
            steps.extend((0..4).map(|_| answers(dice)));
            steps.extend((0..=dice.below(4)).map(|_| press(KeyCode::Right)));
            steps.extend((0..dice.below(8)).map(|_| press(KeyCode::Enter)));
            steps.push(press(KeyCode::Esc));
        }
        let make = || boarded(seed);
        if let Err(found) = super::walk(&make, &steps) {
            panic!("{}", told(seed, &steps, &found));
        }
    }
}

/// Walks the steps in the file `WALK_FILE` on the ship of `WALK_FROM`, with `WALK_KOREAN` one on
/// which everything is Korean, and shows the last screen.
#[test]
#[ignore = "for a walk that was written down"]
fn a_walk_that_was_written_down() {
    let file = std::env::var("WALK_FILE").expect("WALK_FILE");
    let steps = steps(&std::fs::read_to_string(file).expect("its steps"));
    let seed = number("WALK_FROM", 1);
    if std::env::var("WALK_KOREAN").is_ok() {
        super::write_korean();
    }
    let make = || boarded(seed);
    match super::run(&make, &steps) {
        Ok(n) => println!("{n} steps, and all holds"),
        Err(found) => panic!("{}", told(seed, &steps, &found)),
    }
}
