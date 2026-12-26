//! The engine as the screen has it. What it is asked for can take long: a commit waits for the
//! disk and for crews that write, a World is read whole. So under [`crate::run`] it works on a
//! thread of its own ([`TuiOptions::aside`]), one thing after the other. What the bridge asks
//! anew all the time is asked there for it, and the last answers are kept here; what a key asks
//! for is waited for, and the screen goes on meanwhile ([`Tui::ask_engine`]).
//!
//! [`TuiOptions::aside`]: crate::TuiOptions::aside

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;

use theseus_genesis::Genesis;
use theseus_lang::{Lang, Phrase, Setting};
use theseus_ledger::{ActOption, Mode, TaskId};

use crate::app::Tui;
use crate::connect::{Heard, Job};
use crate::ground::Trouble;
use crate::roster::{Hidden, Roster};
use crate::woke::{Woke, worker};
use crate::{Bridge, Command, Fonts, Live, Reply, Speaking};

/// The thread the engine works on.
pub(crate) const ENGINE: &str = "engine";

pub(crate) enum Engine {
    /// On this thread.
    Here(Box<dyn Bridge>),
    /// On this thread until the bridge runs.
    Free(Box<dyn Bridge + Send>),
    Aside(Box<Aside>),
}

/// Something for the engine to do.
type Ask = Box<dyn FnOnce(&mut dyn Bridge) + Send>;

pub(crate) struct Aside {
    /// `None`: the bridge closes.
    asks: Option<Sender<Ask>>,
    thread: Option<JoinHandle<()>>,
    told: Sender<Woke>,
    live: Arc<dyn Live>,
    commands: &'static [Command],
    /// The number of the last round asked for, and of the last that came.
    asked: u64,
    came: u64,
    /// The last round asked for before the ground was looked at by itself ([`Engine::felt`]).
    felt: u64,
    /// What to ask in the next round.
    wants: Wants,
    last: Round,
}

/// What a round asks besides what every round does.
#[derive(Default, Clone)]
struct Wants {
    /// The World changed, and whether there is one.
    world: Option<bool>,
    moot: BTreeSet<String>,
    plans: BTreeSet<TaskId>,
    /// Something was refused, and it may be for the ground.
    doubt: bool,
}

/// What the engine answered to all that is asked anew all the time.
#[derive(Default)]
pub(crate) struct Round {
    pub n: u64,
    ground: Option<Trouble>,
    news: Vec<Reply>,
    heard: Vec<(Job, Heard)>,
    roster: Option<Arc<Roster>>,
    genesis: Option<Genesis>,
    refused: BTreeMap<TaskId, Phrase>,
    queued: BTreeSet<TaskId>,
    dreaming: Option<bool>,
    fonts: Option<Fonts>,
    language: Option<Setting>,
    yolo: Option<ActOption>,
    world: Option<Inspected>,
    moot: BTreeMap<String, Option<Phrase>>,
    plans: BTreeMap<TaskId, bool>,
}

/// Why nothing can start on this branch, and what is wrong with the World.
pub(crate) type Inspected = (Option<Phrase>, Vec<(String, Phrase)>);

fn inspect(b: &mut dyn Bridge, blank: bool) -> Inspected {
    let adrift = if blank { b.adrift() } else { None };
    (adrift, b.trouble())
}

impl Round {
    fn of(n: u64, b: &mut dyn Bridge, wants: Wants) -> Round {
        // in this order: a job's last word is heard no later than what came of it is seen
        let heard = b.heard();
        // it may have news
        let ground = b.ground(wants.doubt);
        Round {
            n,
            ground,
            roster: b.roster(),
            heard,
            news: b.news(),
            genesis: b.genesis(),
            refused: b.refused(),
            queued: b.queued(),
            dreaming: b.dreaming(),
            fonts: b.fonts(),
            language: b.language(),
            yolo: b.yolo(),
            world: wants.world.map(|blank| inspect(b, blank)),
            plans: wants.plans.into_iter().map(|t| (t, b.plans(t))).collect(),
            moot: (wants.moot.into_iter())
                .map(|line| {
                    let why = b.moot(&line);
                    (line, why)
                })
                .collect(),
        }
    }
}

fn work(mut bridge: Box<dyn Bridge + Send>, asks: &Receiver<Ask>) {
    // somebody waits for what it says
    theseus_ledger::be_brief();
    while let Ok(ask) = asks.recv() {
        ask(&mut *bridge);
    }
    // the engine ends here, on its own thread
}

impl Aside {
    fn new(
        mut bridge: Box<dyn Bridge + Send>,
        live: Arc<dyn Live>,
        told: Sender<Woke>,
    ) -> io::Result<Aside> {
        let (asks, to) = channel();
        let commands = bridge.commands();
        // what the screen begins with
        let last = Round {
            genesis: bridge.genesis(),
            refused: bridge.refused(),
            queued: bridge.queued(),
            dreaming: bridge.dreaming(),
            fonts: bridge.fonts(),
            language: bridge.language(),
            yolo: bridge.yolo(),
            ..Round::default()
        };
        let thread = worker(ENGINE, told.clone(), move || work(bridge, &to))?;
        Ok(Aside {
            asks: Some(asks),
            thread: Some(thread),
            told,
            live,
            commands,
            asked: 0,
            came: 0,
            felt: 0,
            wants: Wants::default(),
            last,
        })
    }

    /// `false`: the engine is gone.
    fn ask(&self, ask: impl FnOnce(&mut dyn Bridge) + Send + 'static) -> bool {
        let asks = self.asks.as_ref();
        asks.is_some_and(|to| to.send(Box::new(ask)).is_ok())
    }
}

impl Drop for Aside {
    /// What the engine was asked for is done before the bridge ends.
    fn drop(&mut self) {
        self.asks = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Engine {
    /// From now on the engine works on a thread of its own, if it can. `told` hears of what it
    /// has to say.
    pub fn go_aside(&mut self, told: Sender<Woke>) -> io::Result<()> {
        let gone = Engine::Here(Box::new(Gone));
        *self = match std::mem::replace(self, gone) {
            Engine::Free(mut bridge) => {
                let wake = told.clone();
                let wake = Arc::new(move || {
                    let _ = wake.send(Woke::Engine);
                });
                match bridge.live(wake) {
                    Some(live) => Engine::Aside(Box::new(Aside::new(bridge, live, told)?)),
                    None => Engine::Free(bridge),
                }
            }
            other => other,
        };
        Ok(())
    }

    fn here(&mut self) -> Result<&mut dyn Bridge, &mut Aside> {
        match self {
            Engine::Here(b) => Ok(&mut **b),
            Engine::Free(b) => Ok(&mut **b),
            Engine::Aside(a) => Err(a),
        }
    }

    fn seen(&self) -> Result<&dyn Bridge, &Aside> {
        match self {
            Engine::Here(b) => Ok(&**b),
            Engine::Free(b) => Ok(&**b),
            Engine::Aside(a) => Err(a),
        }
    }

    /// Asks for a round, unless one is on its way that nobody needs a later one for. `None`: the
    /// engine is on this thread, and answers when it is asked.
    pub fn round(&mut self, anew: bool) -> Option<u64> {
        let a = self.here().err()?;
        if anew || a.asked == a.came {
            a.asked += 1;
            let (n, wants, told) = (a.asked, std::mem::take(&mut a.wants), a.told.clone());
            let asked = a.ask(move |b| {
                let _ = told.send(Woke::Round(Box::new(Round::of(n, b, wants))));
            });
            if !asked {
                a.came = n;
            }
        }
        Some(a.asked)
    }

    /// The round `n` is here.
    pub fn answered(&self, n: u64) -> bool {
        self.seen().map_or_else(|a| a.came >= n, |_| true)
    }

    /// The engine broke: from now on it says so.
    pub fn broke(&mut self) {
        *self = Engine::Here(Box::new(Gone));
    }

    /// Takes in what the engine answered. What nobody has heard yet of the rounds before stays.
    pub fn hears(&mut self, mut round: Round) {
        let Err(a) = self.here() else {
            return;
        };
        a.came = round.n;
        let stale = round.n <= a.felt;
        let last = &mut a.last;
        if stale {
            round.ground = last.ground.take();
        }
        round.news.splice(..0, last.news.drain(..));
        round.heard.splice(..0, last.heard.drain(..));
        round.roster = round.roster.or(last.roster.take());
        round.world = round.world.or(last.world.take());
        round.plans.append(&mut last.plans);
        a.last = round;
    }

    /// Something was asked that only the engine knows, and the answer is not here yet.
    pub fn curious(&self) -> bool {
        self.seen().is_err_and(|a| {
            a.asked == a.came
                && (a.wants.world.is_some()
                    || a.wants.doubt
                    || !a.wants.plans.is_empty()
                    || a.wants.moot.iter().any(|l| !a.last.moot.contains_key(l)))
        })
    }

    pub fn speaking(&self) -> Option<Speaking> {
        self.seen()
            .map_or_else(|a| a.live.speaking(), |b| b.speaking())
    }

    pub fn hush(&mut self) -> bool {
        self.here().map_or_else(|a| a.live.hush(), |b| b.hush())
    }

    pub fn mode(&self) -> Option<Mode> {
        self.seen().map_or_else(|a| a.live.mode(), |b| b.mode())
    }

    pub fn panel(&self) -> bool {
        self.seen().map_or_else(|a| a.live.panel(), |b| b.panel())
    }

    pub fn shield(&self) -> bool {
        self.seen().map_or_else(|a| a.live.shield(), |b| b.shield())
    }

    pub fn at_sea(&self) -> usize {
        self.seen().map_or_else(|a| a.live.at_sea(), |b| b.at_sea())
    }

    pub fn commands(&self) -> &'static [Command] {
        self.seen().map_or_else(|a| a.commands, |b| b.commands())
    }

    pub fn news(&mut self) -> Vec<Reply> {
        self.here()
            .map_or_else(|a| std::mem::take(&mut a.last.news), |b| b.news())
    }

    pub fn heard(&mut self) -> Vec<(Job, Heard)> {
        self.here()
            .map_or_else(|a| std::mem::take(&mut a.last.heard), |b| b.heard())
    }

    pub fn roster(&mut self) -> Option<Arc<Roster>> {
        self.here()
            .map_or_else(|a| a.last.roster.take(), |b| b.roster())
    }

    pub fn genesis(&mut self) -> Option<Genesis> {
        self.here()
            .map_or_else(|a| a.last.genesis.clone(), |b| b.genesis())
    }

    pub fn refused(&self) -> BTreeMap<TaskId, Phrase> {
        self.seen()
            .map_or_else(|a| a.last.refused.clone(), |b| b.refused())
    }

    pub fn queued(&self) -> BTreeSet<TaskId> {
        self.seen()
            .map_or_else(|a| a.last.queued.clone(), |b| b.queued())
    }

    pub fn dreaming(&self) -> Option<bool> {
        self.seen()
            .map_or_else(|a| a.last.dreaming, |b| b.dreaming())
    }

    pub fn fonts(&mut self) -> Option<Fonts> {
        self.here()
            .map_or_else(|a| a.last.fonts.clone(), |b| b.fonts())
    }

    /// What the user set about the language of the bridge.
    pub fn language(&self) -> Option<Setting> {
        self.seen()
            .map_or_else(|a| a.last.language, |b| b.language())
    }

    /// The bridge speaks `lang` from now on.
    pub fn speaks(&mut self, lang: Lang) {
        self.begin(move |b| b.speaks(lang));
    }

    pub fn yolo(&self) -> Option<ActOption> {
        self.seen()
            .map_or_else(|a| a.last.yolo.clone(), |b| b.yolo())
    }

    /// `None`: it can be chosen, or nobody has asked before.
    pub fn moot(&mut self, line: &str) -> Option<Phrase> {
        match self.here() {
            Ok(b) => b.moot(line),
            Err(a) => {
                a.wants.moot.insert(line.to_owned());
                a.last.moot.get(line).cloned().flatten()
            }
        }
    }

    /// `None`: the answer is on its way.
    pub fn plans(&mut self, offer: TaskId) -> Option<bool> {
        match self.here() {
            Ok(b) => Some(b.plans(offer)),
            Err(a) => {
                let known = a.last.plans.get(&offer).copied();
                if known.is_none() {
                    a.wants.plans.insert(offer);
                }
                known
            }
        }
    }

    /// What the engine makes of the World, once after it `changed`.
    pub fn world(&mut self, changed: bool, blank: bool) -> Option<Inspected> {
        match self.here() {
            Ok(b) => changed.then(|| inspect(b, blank)),
            Err(a) => {
                if changed {
                    a.wants.world = Some(blank);
                    a.last.world = None;
                }
                a.last.world.take()
            }
        }
    }

    /// What is wrong under the project. With a `doubt` it is looked at closely, in the next round.
    pub fn ground(&mut self, doubt: bool) -> Option<Trouble> {
        self.here().map_or_else(
            |a| {
                a.wants.doubt |= doubt;
                a.last.ground.clone()
            },
            |b| b.ground(doubt),
        )
    }

    /// The ground was looked at just now. The rounds on their way do not know that yet.
    pub fn felt(&mut self, ground: Option<Trouble>) {
        if let Err(a) = self.here() {
            a.felt = a.asked;
            a.last.ground = ground;
        }
    }

    /// Has the engine begin something it answers to later, if at all.
    fn begin(&mut self, does: impl FnOnce(&mut dyn Bridge) + Send + 'static) {
        match self.here() {
            Ok(b) => does(b),
            Err(a) => {
                a.ask(does);
            }
        }
    }

    pub fn answer_left(&mut self) {
        self.begin(|b| b.answer_left());
    }

    pub fn sign_in(&mut self, job: Job, provider: String) {
        self.begin(move |b| b.sign_in(job, &provider));
    }

    pub fn answer(&mut self, job: Job, answer: Hidden) {
        self.begin(move |b| b.answer(job, answer));
    }

    pub fn store_key(
        &mut self,
        job: Job,
        provider: String,
        key: Hidden,
        settings: Vec<(String, String)>,
    ) {
        self.begin(move |b| b.store_key(job, &provider, key, settings));
    }

    pub fn cancel(&mut self, job: Job) {
        self.begin(move |b| b.cancel(job));
    }
}

/// What stands in for the engine while it moves to its thread.
pub(crate) struct Gone;

impl Bridge for Gone {
    fn submit(&mut self, _: &str) -> Reply {
        Err(broke())
    }
    fn answer_petition(&mut self, _: theseus_ledger::PetitionId, _: &str) -> Reply {
        Err(broke())
    }
    fn request_correction(&mut self, _: theseus_ledger::EntryId, _: &str) -> Reply {
        Err(broke())
    }
}

pub(crate) fn broke() -> Phrase {
    Phrase::of(|l| l.note.broke)
}

impl Tui {
    /// Has the engine do something for the sovereign, and waits for what it says. The screen goes
    /// on meanwhile, and keys pressed by then come after it. `None`: the engine broke.
    pub(crate) fn ask_engine<R: Send + 'static>(
        &mut self,
        ask: impl FnOnce(&mut dyn Bridge) -> R + Send + 'static,
    ) -> Option<R> {
        let a = match self.bridge.here() {
            Ok(b) => return Some(ask(b)),
            Err(a) => a,
        };
        let (says, said) = channel();
        let told = a.told.clone();
        let sent = a.ask(move |b| {
            let _ = says.send(ask(b));
            let _ = told.send(Woke::Engine);
        });
        if !sent {
            return None;
        }
        if self.stage.is_none() {
            return said.recv().ok();
        }
        self.dirty = true;
        let answer = loop {
            match said.try_recv() {
                Ok(answer) => break Some(answer),
                Err(TryRecvError::Disconnected) => break None,
                Err(TryRecvError::Empty) => {}
            }
            // an engine that breaks at this only tells of its end
            let ends = |w: &Woke| matches!(w, Woke::Engine | Woke::Died(ENGINE));
            if let Some(died @ Woke::Died(_)) = self.meanwhile(None, ends) {
                self.hear_of(died);
            }
        };
        self.dirty = true;
        answer
    }

    /// [`Tui::ask_engine`], for what is answered in words.
    pub(crate) fn has_engine(
        &mut self,
        ask: impl FnOnce(&mut dyn Bridge) -> Reply + Send + 'static,
    ) -> Reply {
        self.ask_engine(ask).unwrap_or_else(|| Err(broke()))
    }
}
