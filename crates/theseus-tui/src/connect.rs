//! Connecting a model: `/models`, one step after another. This is `spec/Connect.tla` as a pure
//! state machine: events in, at most one [`Effect`] out, no I/O and no clock. The TUI turns keys
//! into events and carries the effects to the [`Bridge`](crate::Bridge); the test below puts the
//! same machine in the spec's world.

use ratatui::crossterm::event::KeyCode;
use unicode_segmentation::UnicodeSegmentation;

use crate::roster::{Hidden, Provider};

/// Work the engine does in the background: a sign-in, or storing a key. Never 0.
pub type Job = u64;

/// What the engine says about a [`Job`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// Open this address in a browser; the sign-in goes on by itself once the browser is done.
    Open {
        url: String,
    },
    /// Open `url` on any device and enter `code` there.
    Code {
        url: String,
        code: String,
    },
    Notice(String),
    Asked(Question),
    /// The sign-in is over. `Err`: why nothing was stored.
    SignInEnded(Result<(), String>),
    KeyStored(Result<(), String>),
}

/// A question a sign-in asks. It may go on without the answer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Question {
    pub message: String,
    /// The answers to pick from, as (answer, label). Empty: free text.
    pub options: Vec<(String, String)>,
    /// Do not echo what is typed.
    pub secret: bool,
}

/// The two ways to key a provider that has both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Way {
    SignIn,
    Key,
}

/// Each variant is an action of the spec, but for `Moved`, which it does not model, and
/// `ModelChosen`, whose outcome (`AliasSet` or `AliasRefused`) the engine decides on the spot.
#[derive(Clone, Debug)]
pub(crate) enum Event {
    Open,
    AliasChosen(String),
    /// `again`: key it anew, though it is ready.
    ProviderChosen {
        provider: Provider,
        again: bool,
    },
    WayChosen(Way),
    /// An editing key, on a screen with a line to type in.
    Typed(KeyCode),
    /// The list's cursor goes to this row.
    Moved(usize),
    SettingGiven,
    KeyGiven,
    /// `Some`: the answer picked; `None`: the one typed.
    Answered(Option<String>),
    /// `provider/id`.
    ModelChosen(String),
    AliasSet,
    AliasRefused(String),
    Heard(Job, Heard),
    Back,
    Cancel,
}

/// What the engine must do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    SignIn {
        job: Job,
        provider: String,
    },
    StoreKey {
        job: Job,
        provider: String,
        key: Hidden,
        settings: Vec<(String, String)>,
    },
    Answer {
        job: Job,
        text: Hidden,
    },
    Cancel(Job),
    /// Its outcome comes back at once, as `AliasSet` or `AliasRefused`.
    SetAlias {
        alias: String,
        model: String,
    },
}

/// The alias being connected, and the provider chosen for it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct For {
    pub alias: String,
    pub provider: Provider,
}

/// What a running sign-in has shown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Shown {
    pub url: Option<String>,
    pub code: Option<String>,
    pub notices: Vec<String>,
    pub question: Option<Question>,
}

/// The screen: the spec's `pc`, with what belongs to it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Step {
    Closed,
    Aliases,
    Providers {
        alias: String,
    },
    Ways(For),
    /// Asks for the setting after those in `given`.
    Settings {
        who: For,
        given: Vec<(String, String)>,
    },
    Key {
        who: For,
        given: Vec<(String, String)>,
    },
    Storing {
        who: For,
        given: Vec<(String, String)>,
        job: Job,
    },
    SigningIn {
        who: For,
        job: Job,
        shown: Shown,
    },
    Models(For),
}

/// A line being typed. It may be a secret, so `Debug` never prints it.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Typed {
    pub text: String,
    /// In chars.
    pub cursor: usize,
}

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typed(***)")
    }
}

impl Typed {
    /// `text`, with the cursor at its end.
    pub fn new(text: String) -> Typed {
        let cursor = text.chars().count();
        Typed { text, cursor }
    }

    /// Types `text` at the cursor.
    pub fn insert(&mut self, text: &str) {
        self.text.insert_str(self.byte(self.cursor), text);
        self.cursor += text.chars().count();
        self.settle();
    }

    /// Does what an editing key does; `false` if `code` is not one. What a person sees as one
    /// character is one: an emoji of several parts, a letter with its accent.
    pub fn edit(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Backspace if self.cursor > 0 => {
                let to = self.before();
                self.text
                    .replace_range(self.byte(to)..self.byte(self.cursor), "");
                self.cursor = to;
                self.settle();
            }
            KeyCode::Delete if self.byte(self.cursor) < self.text.len() => {
                self.text
                    .replace_range(self.byte(self.cursor)..self.byte(self.behind()), "");
                self.settle();
            }
            KeyCode::Left => self.cursor = self.before(),
            KeyCode::Right => self.cursor = self.behind(),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.chars().count(),
            KeyCode::Char(ch) => self.insert(ch.encode_utf8(&mut [0; 4])),
            _ => return false,
        }
        true
    }

    fn byte(&self, chars: usize) -> usize {
        let at = self.text.char_indices().nth(chars);
        at.map_or(self.text.len(), |(i, _)| i)
    }

    /// Where the characters a person sees end, in chars.
    fn edges(&self) -> impl Iterator<Item = usize> {
        self.text.graphemes(true).scan(0, |at, g| {
            *at += g.chars().count();
            Some(*at)
        })
    }

    fn before(&self) -> usize {
        let edges = self.edges().take_while(|e| *e < self.cursor);
        edges.last().unwrap_or(0)
    }

    fn behind(&self) -> usize {
        self.edges()
            .find(|e| *e > self.cursor)
            .unwrap_or(self.cursor)
    }

    /// What was typed or taken away may have made one character of its neighbours. The cursor goes
    /// behind it.
    fn settle(&mut self) {
        if self.cursor > 0 {
            let edge = self.edges().find(|e| *e >= self.cursor);
            self.cursor = edge.unwrap_or(self.cursor);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Connect {
    pub step: Step,
    pub typed: Typed,
    /// The list's cursor. The list may have become shorter since.
    pub pick: usize,
    /// Why the last step did not work.
    pub note: Option<String>,
    /// The last job started.
    jobs: Job,
}

impl Connect {
    pub fn new() -> Connect {
        Connect {
            step: Step::Closed,
            typed: Typed::default(),
            pick: 0,
            note: None,
            jobs: 0,
        }
    }

    /// Takes back what is typed on this screen.
    pub fn clear(&mut self) {
        if self.is_open() && !matches!(self.step, Step::Storing { .. }) {
            self.typed = Typed::default();
            self.pick = 0;
        }
    }

    pub fn is_open(&self) -> bool {
        self.step != Step::Closed
    }

    /// The job this screen waits for.
    pub fn job(&self) -> Option<Job> {
        match &self.step {
            Step::Storing { job, .. } | Step::SigningIn { job, .. } => Some(*job),
            _ => None,
        }
    }

    /// Every move between screens goes through here, which drops what was typed.
    fn go(&mut self, step: Step) {
        self.step = step;
        self.typed = Typed::default();
        self.pick = 0;
        self.note = None;
    }

    fn sign_in(&mut self, who: For) -> Option<Effect> {
        self.jobs += 1;
        let (job, provider) = (self.jobs, who.provider.id.clone());
        self.go(Step::SigningIn {
            who,
            job,
            shown: Shown::default(),
        });
        Some(Effect::SignIn { job, provider })
    }

    /// An event that does not belong to the screen, or comes from a job it does not wait for,
    /// changes nothing.
    pub fn on(&mut self, event: Event) -> Option<Effect> {
        match (self.step.clone(), event) {
            (Step::Closed, Event::Open) => self.go(Step::Aliases),
            (Step::Aliases, Event::AliasChosen(alias)) => self.go(Step::Providers { alias }),
            (Step::Providers { alias }, Event::ProviderChosen { provider, again }) => {
                let who = For { alias, provider };
                match (&who.provider, again) {
                    (p, false) if p.ready => self.go(Step::Models(who)),
                    (p, _) if p.key && p.sign_in => self.go(Step::Ways(who)),
                    (p, _) if p.sign_in => return self.sign_in(who),
                    (p, _) if p.key => self.go(key_door(who)),
                    (p, true) if p.ready => {
                        self.note = Some(format!("{} needs no key", p.name));
                    }
                    (p, _) => {
                        self.note = Some(format!(
                            "{} does not answer. Start it, then choose it again",
                            p.name
                        ));
                    }
                }
            }
            (Step::Ways(who), Event::WayChosen(Way::SignIn)) => return self.sign_in(who),
            (Step::Ways(who), Event::WayChosen(Way::Key)) => self.go(key_door(who)),
            (Step::Settings { who, mut given }, Event::SettingGiven) => {
                let value = self.typed.text.trim().to_owned();
                let name = who.provider.settings[given.len()].clone();
                if value.is_empty() {
                    self.note = Some(format!("{} needs {name}", who.provider.name));
                    return None;
                }
                given.push((name, value));
                self.go(if given.len() < who.provider.settings.len() {
                    Step::Settings { who, given }
                } else {
                    Step::Key { who, given }
                });
            }
            (Step::Key { who, given }, Event::KeyGiven) => {
                let key = Hidden::new(self.typed.text.trim());
                if key.expose().is_empty() {
                    self.note = Some("nothing typed yet".into());
                    return None;
                }
                self.jobs += 1;
                let effect = Effect::StoreKey {
                    job: self.jobs,
                    provider: who.provider.id.clone(),
                    key,
                    settings: given.clone(),
                };
                let job = self.jobs;
                self.go(Step::Storing { who, given, job });
                return Some(effect);
            }
            (
                Step::SigningIn {
                    who,
                    job,
                    mut shown,
                },
                Event::Answered(picked),
            ) if shown.question.is_some() => {
                let text = Hidden::new(picked.unwrap_or_else(|| self.typed.text.clone()));
                shown.question = None;
                self.go(Step::SigningIn { who, job, shown });
                return Some(Effect::Answer { job, text });
            }
            (Step::Models(who), Event::ModelChosen(model)) => {
                return Some(Effect::SetAlias {
                    alias: who.alias,
                    model,
                });
            }
            (Step::Models(_), Event::AliasSet) => self.go(Step::Closed),
            (Step::Models(who), Event::AliasRefused(why)) => {
                self.go(Step::Providers { alias: who.alias });
                self.note = Some(why);
            }
            (_, Event::Heard(job, heard)) if self.job() == Some(job) => self.heard(heard),
            (step, Event::Back) => {
                let cancel = self.job().map(Effect::Cancel);
                self.go(before(step));
                return cancel;
            }
            (_, Event::Cancel) => {
                let cancel = self.job().map(Effect::Cancel);
                self.go(Step::Closed);
                return cancel;
            }
            (step, Event::Typed(code)) if step.types() => {
                if self.typed.edit(code) {
                    self.pick = 0;
                    self.note = None;
                }
            }
            (_, Event::Moved(row)) => self.pick = row,
            _ => {}
        }
        None
    }

    /// News of the job the screen waits for.
    fn heard(&mut self, heard: Heard) {
        match (self.step.clone(), heard) {
            (Step::Storing { who, .. }, Heard::KeyStored(Ok(()))) => self.go(Step::Models(who)),
            (Step::Storing { who, given, .. }, Heard::KeyStored(Err(why))) => {
                self.go(Step::Key { who, given });
                self.note = Some(why);
            }
            (Step::SigningIn { who, .. }, Heard::SignInEnded(Ok(()))) => {
                self.go(Step::Models(who));
            }
            (Step::SigningIn { who, .. }, Heard::SignInEnded(Err(why))) => {
                self.go(before_way(who));
                self.note = Some(why);
            }
            (
                Step::SigningIn {
                    who,
                    job,
                    mut shown,
                },
                heard,
            ) => {
                match heard {
                    Heard::Open { url } => shown.url = Some(url),
                    Heard::Code { url, code } => {
                        (shown.url, shown.code) = (Some(url), Some(code));
                    }
                    Heard::Notice(notice) => shown.notices.push(notice),
                    Heard::Asked(question) => {
                        shown.question = Some(question);
                        return self.go(Step::SigningIn { who, job, shown });
                    }
                    Heard::SignInEnded(_) | Heard::KeyStored(_) => {}
                }
                self.step = Step::SigningIn { who, job, shown };
            }
            _ => {}
        }
    }
}

impl Step {
    /// The screen has a line to type in.
    fn types(&self) -> bool {
        match self {
            Step::Providers { .. } | Step::Models(_) | Step::Settings { .. } | Step::Key { .. } => {
                true
            }
            Step::SigningIn { shown, .. } => shown
                .question
                .as_ref()
                .is_some_and(|question| question.options.is_empty()),
            Step::Closed | Step::Aliases | Step::Ways(_) | Step::Storing { .. } => false,
        }
    }
}

/// Where keying a provider begins: its first setting, or the key itself.
fn key_door(who: For) -> Step {
    let given = Vec::new();
    if who.provider.settings.is_empty() {
        Step::Key { who, given }
    } else {
        Step::Settings { who, given }
    }
}

/// The screen before a provider's own: the two ways where it has both, else the providers.
fn before_way(who: For) -> Step {
    if who.provider.key && who.provider.sign_in {
        Step::Ways(who)
    } else {
        Step::Providers { alias: who.alias }
    }
}

fn before(step: Step) -> Step {
    match step {
        Step::Closed | Step::Aliases => Step::Closed,
        Step::Providers { .. } => Step::Aliases,
        Step::Ways(who) | Step::Models(who) => Step::Providers { alias: who.alias },
        Step::Settings { who, mut given } | Step::Key { who, mut given } => match given.pop() {
            Some(_) => Step::Settings { who, given },
            None => before_way(who),
        },
        Step::Storing { who, given, .. } => Step::Key { who, given },
        Step::SigningIn { who, .. } => before_way(who),
    }
}

/// [`Connect`] in the world of `spec/Connect.tla`: with Connect.cfg's constants it must reach
/// TLC's state graph, state for state and labelled edge for edge (the digest is of TLC's
/// `-dump dot,actionlabels` output, written the same way), with every property checked on the way.
#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use theseus_ledger::content_hash;

    use super::*;

    /// From, action, to.
    type Steps = BTreeSet<(usize, &'static str, usize)>;
    type Machine = dyn Fn(&mut Connect, Event) -> Option<Effect>;

    const MAX_JOBS: usize = 2;
    const STATES: usize = 80_912;
    const EDGES: usize = 720_096;
    const DIGEST: &str = "f7494fc7491f775b51e66ee7e1df039dd9cff6770fbfb6d1ebdbd747ae5e524e";
    const PROVIDERS: [&str; 3] = ["k", "o", "b"];
    const ALIASES: [&str; 2] = ["Deep", "Fast"];

    fn provider(p: usize, ready: bool) -> Provider {
        Provider {
            id: PROVIDERS[p].into(),
            ready,
            key: p != 1,
            sign_in: p != 0,
            settings: if p == 0 {
                vec!["ACCOUNT".into()]
            } else {
                Vec::new()
            },
            ..Provider::default()
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    enum Work {
        Unused,
        /// The kind (`store` or `signin`), the provider, and whether it was cancelled.
        Alive(&'static str, usize, bool),
        Ended,
    }

    #[derive(Clone, PartialEq, Eq, Hash)]
    struct World {
        connect: Connect,
        jobs: [Work; MAX_JOBS],
        ready: [bool; 3],
        set: [Option<usize>; 2],
    }

    fn index(id: &str) -> usize {
        PROVIDERS.iter().position(|p| *p == id).unwrap()
    }

    impl World {
        /// The machine takes `event` and the world does what it asks for. `None`: it asks for a
        /// job more than the spec allows.
        fn feed(&self, machine: &Machine, event: Event) -> Option<World> {
            let mut world = self.clone();
            let mut next = Some(event);
            while let Some(event) = next.take() {
                let effect = machine(&mut world.connect, event);
                match effect {
                    None | Some(Effect::Answer { .. }) => {}
                    Some(Effect::SignIn { job, provider }) => {
                        *world.jobs.get_mut(job as usize - 1)? =
                            Work::Alive("signin", index(&provider), false);
                    }
                    Some(Effect::StoreKey { job, provider, .. }) => {
                        *world.jobs.get_mut(job as usize - 1)? =
                            Work::Alive("store", index(&provider), false);
                    }
                    Some(Effect::Cancel(job)) => {
                        if let Work::Alive(_, _, cancelled) = &mut world.jobs[job as usize - 1] {
                            *cancelled = true;
                        }
                    }
                    Some(Effect::SetAlias { alias, model }) => {
                        let p = index(&model);
                        next = Some(if world.ready[p] {
                            let first = alias == "Deep" && world.set == [None, None];
                            for (a, set) in world.set.iter_mut().enumerate() {
                                if ALIASES[a] == alias || first {
                                    *set = Some(p);
                                }
                            }
                            Event::AliasSet
                        } else {
                            Event::AliasRefused(String::new())
                        });
                    }
                }
            }
            // No later step depends on the note's words, or on how the provider stood when it was
            // chosen.
            world.connect.note = None;
            match &mut world.connect.step {
                Step::Ways(who)
                | Step::Settings { who, .. }
                | Step::Key { who, .. }
                | Step::Storing { who, .. }
                | Step::SigningIn { who, .. }
                | Step::Models(who) => who.provider.ready = false,
                Step::Closed | Step::Aliases | Step::Providers { .. } => {}
            }
            Some(world)
        }

        fn successors(&self, machine: &Machine) -> Vec<(&'static str, World)> {
            let mut events: Vec<(&'static str, Event)> = Vec::new();
            let mut next = Vec::new();
            match &self.connect.step {
                Step::Closed => events.push(("Open", Event::Open)),
                Step::Aliases => {
                    events.extend(ALIASES.map(|a| ("AliasChosen", Event::AliasChosen(a.into()))));
                }
                Step::Providers { .. } => {
                    for (p, ready) in self.ready.into_iter().enumerate() {
                        for again in [false, true] {
                            let provider = provider(p, ready);
                            let event = Event::ProviderChosen { provider, again };
                            events.push(("ProviderChosen", event));
                        }
                    }
                }
                Step::Ways(_) => events
                    .extend([Way::SignIn, Way::Key].map(|w| ("WayChosen", Event::WayChosen(w)))),
                Step::Settings { .. } => {
                    let typed = self.feed(machine, Event::Typed(KeyCode::Char('x')));
                    let typed = typed.expect("typing starts no job");
                    next.extend(
                        typed
                            .feed(machine, Event::SettingGiven)
                            .map(|w| ("SettingGiven", w)),
                    );
                }
                Step::Key { .. } if self.connect.typed.text.is_empty() => {
                    events.push(("Typed", Event::Typed(KeyCode::Char('x'))));
                }
                Step::Key { .. } => events.push(("KeyGiven", Event::KeyGiven)),
                Step::SigningIn { shown, .. } if shown.question.is_some() => {
                    events.push(("Answered", Event::Answered(None)));
                    if self.connect.typed.text.is_empty() {
                        events.push(("Typed", Event::Typed(KeyCode::Char('x'))));
                    }
                }
                Step::Models(who) => {
                    let p = index(&who.provider.id);
                    let action = if self.ready[p] {
                        "AliasSet"
                    } else {
                        "AliasRefused"
                    };
                    events.push((action, Event::ModelChosen(who.provider.id.clone())));
                }
                Step::Storing { .. } | Step::SigningIn { .. } => {}
            }
            if self.connect.is_open() {
                events.extend([("Back", Event::Back), ("Cancel", Event::Cancel)]);
            }
            for (action, event) in events {
                next.extend(self.feed(machine, event).map(|world| (action, world)));
            }
            for (j, work) in self.jobs.iter().enumerate() {
                let Work::Alive(kind, p, _) = *work else {
                    continue;
                };
                let job = j as Job + 1;
                if kind == "signin" {
                    let question = Heard::Asked(Question {
                        message: String::new(),
                        options: Vec::new(),
                        secret: true,
                    });
                    next.extend(
                        self.feed(machine, Event::Heard(job, question))
                            .map(|world| ("Asked", world)),
                    );
                }
                for ok in [true, false] {
                    let mut world = self.clone();
                    world.jobs[j] = Work::Ended;
                    world.ready[p] |= ok;
                    let outcome = if ok { Ok(()) } else { Err(String::new()) };
                    let (action, heard) = match kind {
                        "signin" => ("SignInEnded", Heard::SignInEnded(outcome)),
                        _ => ("KeyStored", Heard::KeyStored(outcome)),
                    };
                    next.extend(
                        world
                            .feed(machine, Event::Heard(job, heard))
                            .map(|world| (action, world)),
                    );
                }
            }
            for p in 0..PROVIDERS.len() {
                let mut world = self.clone();
                world.ready[p] = !world.ready[p];
                next.push(("StandingChanged", world));
            }
            next
        }

        fn pc(&self) -> (&'static str, &str, &str) {
            let at = |pc, who: &'_ For| -> (&'static str, String, String) {
                (pc, who.alias.clone(), who.provider.id.clone())
            };
            let nobody = || "Nobody".to_owned();
            let (pc, alias, provider) = match &self.connect.step {
                Step::Closed => ("closed", nobody(), nobody()),
                Step::Aliases => ("aliases", nobody(), nobody()),
                Step::Providers { alias } => ("providers", alias.clone(), nobody()),
                Step::Ways(who) => at("ways", who),
                Step::Settings { who, .. } => at("settings", who),
                Step::Key { who, .. } => at("key", who),
                Step::Storing { who, .. } => at("storing", who),
                Step::SigningIn { who, shown, .. } if shown.question.is_some() => at("asked", who),
                Step::SigningIn { who, .. } => at("signin", who),
                Step::Models(who) => at("models", who),
            };
            let known = |name: String| {
                let all = ALIASES.iter().chain(&PROVIDERS).chain(&["Nobody"]);
                *all.into_iter().find(|n| **n == name).unwrap()
            };
            (pc, known(alias), known(provider))
        }

        /// The state as one line, as TLC's dump is rewritten to get the digest above.
        fn line(&self) -> String {
            let flag = |b: bool| if b { "T" } else { "F" };
            let name = |p: Option<usize>| p.map_or("Nobody", |p| PROVIDERS[p]);
            let (pc, alias, provider) = self.pc();
            let jobs = self.jobs.map(|work| match work {
                Work::Unused => "unused:none:Nobody".to_owned(),
                Work::Ended => "ended:none:Nobody".to_owned(),
                Work::Alive(kind, p, cancelled) => {
                    let st = if cancelled { "cancelled" } else { "running" };
                    format!("{st}:{kind}:{}", PROVIDERS[p])
                }
            });
            format!(
                "pc={pc} alias={alias} prov={provider} typed={} job={} jobs={} ready={} set={}",
                flag(!self.connect.typed.text.is_empty()),
                self.connect.job().unwrap_or(0),
                jobs.join(","),
                self.ready.map(flag).join(","),
                self.set.map(name).join(","),
            )
        }

        fn broken_invariant(&self, machine: &Machine) -> Option<&'static str> {
            let closes = |event| {
                self.feed(machine, event)
                    .is_some_and(|after| after.connect.step != self.connect.step)
            };
            let running = |j: usize| matches!(self.jobs[j], Work::Alive(_, _, false));
            let signing_in: Vec<usize> = (0..MAX_JOBS)
                .filter(|&j| running(j) && matches!(self.jobs[j], Work::Alive("signin", ..)))
                .collect();
            let shown = match self.connect.step {
                Step::SigningIn { job, .. } => Some(job as usize - 1),
                _ => None,
            };
            [
                (
                    "LeavingIsPossible",
                    !self.connect.is_open() || (closes(Event::Back) && closes(Event::Cancel)),
                ),
                (
                    "LeavingEndsSignIn",
                    signing_in.iter().all(|&j| shown == Some(j)),
                ),
                ("OneSignIn", signing_in.len() <= 1),
                (
                    "WaitsForItsJob",
                    self.connect
                        .job()
                        .is_none_or(|job| running(job as usize - 1)),
                ),
            ]
            .into_iter()
            .find_map(|(name, holds)| (!holds).then_some(name))
        }

        fn broken_step(&self, after: &World) -> Option<&'static str> {
            let late = (0..MAX_JOBS).any(|j| {
                matches!(self.jobs[j], Work::Alive(_, _, true)) && after.jobs[j] == Work::Ended
            });
            if late && (after.connect != self.connect || after.set != self.set) {
                return Some("LateChangesNothing");
            }
            for a in 0..ALIASES.len() {
                if after.set[a] == self.set[a] {
                    continue;
                }
                let chosen = match &self.connect.step {
                    Step::Models(who) => {
                        let p = index(&who.provider.id);
                        let first = who.alias == "Deep" && self.set == [None, None];
                        self.ready[p]
                            && after.set[a] == Some(p)
                            && (who.alias == ALIASES[a] || first)
                    }
                    _ => false,
                };
                if !chosen {
                    return Some("AliasByChoice");
                }
            }
            if after.pc().0 != self.pc().0 && !after.connect.typed.text.is_empty() {
                return Some("SecretDropped");
            }
            None
        }
    }

    /// Every world there is, and the steps between them.
    fn explore(machine: &Machine) -> Result<(Vec<World>, Steps), &'static str> {
        let mut worlds: Vec<World> = (0..8)
            .map(|bits| World {
                connect: Connect::new(),
                jobs: [Work::Unused; MAX_JOBS],
                ready: [bits & 1 > 0, bits & 2 > 0, bits & 4 > 0],
                set: [None, None],
            })
            .collect();
        let mut index: HashMap<World, usize> = worlds.iter().cloned().zip(0..).collect();
        let mut steps = Steps::new();
        let mut from = 0;
        while from < worlds.len() {
            let world = worlds[from].clone();
            for (action, after) in world.successors(machine) {
                if let Some(broken) = world.broken_step(&after) {
                    return Err(broken);
                }
                let to = match index.get(&after) {
                    Some(to) => *to,
                    None => {
                        if let Some(broken) = after.broken_invariant(machine) {
                            return Err(broken);
                        }
                        index.insert(after.clone(), worlds.len());
                        worlds.push(after);
                        worlds.len() - 1
                    }
                };
                steps.insert((from, action, to));
            }
            from += 1;
        }
        Ok((worlds, steps))
    }

    #[test]
    fn what_a_person_sees_as_one_character_is_one() {
        // a family, a flag, an accent of its own, a heart that is an emoji
        let whole = [
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
            "\u{1f1f0}\u{1f1f7}",
            "e\u{301}",
            "\u{2764}\u{fe0f}",
        ];
        for one in whole {
            let mut line = Typed::new(format!("a{one}b"));
            line.edit(KeyCode::Left);
            line.edit(KeyCode::Left);
            assert_eq!(line.cursor, 1, "{one}");
            line.edit(KeyCode::Right);
            assert_eq!(line.cursor, 1 + one.chars().count(), "{one}");
            line.edit(KeyCode::Backspace);
            assert_eq!((line.text.as_str(), line.cursor), ("ab", 1), "{one}");
            line.insert(one);
            line.cursor = 1;
            line.edit(KeyCode::Delete);
            assert_eq!(line.text, "ab", "{one}");
        }
        // what comes together by typing before it is one as well
        let mut line = Typed::new("\u{301}".into());
        line.edit(KeyCode::Home);
        line.edit(KeyCode::Char('e'));
        assert_eq!(line.cursor, 2);
    }

    #[test]
    fn the_flow_reaches_exactly_the_state_graph_tlc_reaches() {
        let (worlds, steps) = explore(&Connect::on).expect("every property holds");
        assert_eq!(worlds.len(), STATES);
        assert_eq!(steps.len(), EDGES);
        // The states in order, then the steps between them by their place in it.
        let lines: Vec<String> = worlds.iter().map(World::line).collect();
        let mut order: Vec<usize> = (0..lines.len()).collect();
        order.sort_unstable_by_key(|&i| &lines[i]);
        let mut place = vec![0; lines.len()];
        for (n, &i) in order.iter().enumerate() {
            place[i] = n;
        }
        let steps: Steps = steps
            .into_iter()
            .map(|(from, action, to)| (place[from], action, place[to]))
            .collect();
        let mut text: String = order.iter().map(|&i| format!("{}\n", lines[i])).collect();
        text.extend(
            steps
                .iter()
                .map(|(from, action, to)| format!("{from} -{action}-> {to}\n")),
        );
        assert_eq!(content_hash(text.as_bytes()), DIGEST);
    }

    /// The properties bite: each broken machine trips the one it breaks.
    #[test]
    fn broken_machines_are_caught() {
        let leaves_the_job_running = |connect: &mut Connect, event: Event| {
            connect
                .on(event)
                .filter(|effect| !matches!(effect, Effect::Cancel(_)))
        };
        let is_stuck_while_storing =
            |connect: &mut Connect, event: Event| match (&connect.step, &event) {
                (Step::Storing { .. }, Event::Back) => None,
                _ => connect.on(event),
            };
        let hears_any_job = |connect: &mut Connect, event: Event| match event {
            Event::Heard(job, heard) => {
                connect.on(Event::Heard(connect.job().unwrap_or(job), heard))
            }
            event => connect.on(event),
        };
        let keeps_what_was_typed = |connect: &mut Connect, event: Event| {
            let typed = connect.typed.clone();
            let back = matches!((&connect.step, &event), (Step::Key { .. }, Event::Back));
            let effect = connect.on(event);
            if back {
                connect.typed = typed;
            }
            effect
        };
        let chooses_by_itself = |connect: &mut Connect, event: Event| {
            let effect = connect.on(event);
            match &connect.step {
                Step::Models(who) if effect.is_none() => Some(Effect::SetAlias {
                    alias: who.alias.clone(),
                    model: who.provider.id.clone(),
                }),
                _ => effect,
            }
        };
        let mutants: [(&Machine, &str); 5] = [
            (&leaves_the_job_running, "LeavingEndsSignIn"),
            (&is_stuck_while_storing, "LeavingIsPossible"),
            (&hears_any_job, "LateChangesNothing"),
            (&keeps_what_was_typed, "SecretDropped"),
            (&chooses_by_itself, "AliasByChoice"),
        ];
        for (mutant, property) in mutants {
            assert_eq!(explore(mutant).err(), Some(property));
        }
    }
}
