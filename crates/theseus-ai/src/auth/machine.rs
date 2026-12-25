//! How one request gets its credential: the per-request steps of `spec/Connection.tla`.
//!
//! No I/O and no clock. The driver ([`super::store::Store::find`]) does what the state it is in
//! asks for and feeds back what happened; the test below puts the same machine in the spec's world.

/// What the store holds for a provider.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Held<K, T> {
    Nothing,
    Key(K),
    OAuth { token: T, fresh: bool },
}

/// What a request goes out with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Found<K, T> {
    Key(K),
    Token(T),
    /// The environment's own: nothing is stored.
    Ambient,
}

/// Where a request stands: `pc`, `got` and `using` of the spec. `E`: why a refresh failed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Request<K, T, E> {
    /// Reads the store next, without the lock.
    Idle,
    /// Needs the lock.
    Waiting,
    /// Has the lock and looks at the store again.
    Holding,
    /// Trades this stale token at the provider.
    Exchanging(T),
    /// Must store this token: the one in the store is dead.
    Persisting(T),
    Ready(Found<K, T>),
    /// `None`: nothing is stored and the environment has nothing.
    Refused(Option<E>),
}

/// What happened to a request.
#[derive(Clone, Debug)]
pub(super) enum Event<K, T, E> {
    Read { held: Held<K, T>, ambient: bool },
    Locked,
    Exchanged(Result<T, E>),
    Persisted,
}

impl<K, T, E> Request<K, T, E> {
    /// The state after `event`; `None` if this state does not wait for it.
    pub(super) fn next(self, event: Event<K, T, E>) -> Option<Self> {
        Some(match (self, event) {
            (Request::Idle, Event::Read { held, ambient }) => match held {
                Held::Key(key) => Request::Ready(Found::Key(key)),
                Held::OAuth { token, fresh: true } => Request::Ready(Found::Token(token)),
                Held::OAuth { fresh: false, .. } => Request::Waiting,
                Held::Nothing if ambient => Request::Ready(Found::Ambient),
                Held::Nothing => Request::Refused(None),
            },
            (Request::Waiting, Event::Locked) => Request::Holding,
            // Another crew may have refreshed the token while this one waited, or the sovereign
            // signed out or stored a key.
            (Request::Holding, Event::Read { held, .. }) => match held {
                Held::OAuth { token, fresh: true } => Request::Ready(Found::Token(token)),
                Held::OAuth {
                    token,
                    fresh: false,
                } => Request::Exchanging(token),
                Held::Nothing | Held::Key(_) => Request::Idle,
            },
            (Request::Exchanging(_), Event::Exchanged(Ok(token))) => Request::Persisting(token),
            (Request::Exchanging(_), Event::Exchanged(Err(error))) => Request::Refused(Some(error)),
            (Request::Persisting(token), Event::Persisted) => Request::Ready(Found::Token(token)),
            _ => return None,
        })
    }

    /// Whether the store's lock is this request's. It is let go the moment this turns false.
    pub(super) fn holds_lock(&self) -> bool {
        matches!(
            self,
            Request::Holding | Request::Exchanging(_) | Request::Persisting(_)
        )
    }

    /// Whether a cancelled request may stop here. Once the exchange has started the old token may
    /// be dead, so the new one must be stored first.
    pub(super) fn may_quit(&self) -> bool {
        !matches!(self, Request::Exchanging(_) | Request::Persisting(_))
    }
}

/// `Request` in the world of `spec/Connection.tla`: with Connection.cfg's constants it must reach
/// TLC's state graph, state for state and labelled edge for edge (digests of TLC's
/// `-dump dot,actionlabels` output, written the same way), with every invariant and action
/// property checked on the way. TLC alone checks the liveness property, `Settles`.
#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashSet, VecDeque};

    use ring::digest::{SHA256, digest};

    use super::*;

    type Crew = Request<(), u8, ()>;
    type Happening = Event<(), u8, ()>;
    type Step = dyn Fn(Crew, Happening) -> Option<Crew>;

    const CREWS: usize = 3;
    const MAX_GEN: u8 = 4;
    const STATES: usize = 26_447;
    const EDGES: usize = 134_822;
    /// With `-workers 1`: TLC's depth is only exact there.
    const DEPTH: usize = 18;
    const STATE_DIGEST: &str = "f62029904797799963c38ee757fe2d87b4f17e7410eca60f79db49d6d8f24b33";
    const EDGE_DIGEST: &str = "e784e6c2acb661b147631bdccb320a69e339e3afa3ea787776f8381091830d59";

    /// The spec's variables. `pc`, `got` and `using` are the crews' own states.
    #[derive(Clone, PartialEq, Eq, Hash)]
    struct World {
        cred: Held<(), u8>,
        ambient: bool,
        valid: u8,
        issued: u8,
        lock: Option<usize>,
        crews: [Crew; CREWS],
        signed_in: bool,
        lost: bool,
    }

    fn using(crew: &Crew) -> (&'static str, u8) {
        match crew {
            Request::Ready(Found::Key(())) => ("key", 0),
            Request::Ready(Found::Token(generation)) => ("oauth", *generation),
            Request::Ready(Found::Ambient) => ("ambient", 0),
            _ => ("none", 0),
        }
    }

    impl World {
        fn new(ambient: bool) -> World {
            World {
                cred: Held::Nothing,
                ambient,
                valid: 0,
                issued: 0,
                lock: None,
                crews: [Request::Idle, Request::Idle, Request::Idle],
                signed_in: false,
                lost: false,
            }
        }

        fn issue(&mut self) -> u8 {
            self.issued += 1;
            self.valid = self.issued;
            self.issued
        }

        /// Crew `c` steps, and lets go of the lock as the driver does.
        fn step(mut self, c: usize, step: &Step, event: Happening) -> World {
            self.crews[c] = step(self.crews[c].clone(), event).expect("the state waits for this");
            if self.lock == Some(c) && !self.crews[c].holds_lock() {
                self.lock = None;
            }
            self
        }

        fn successors(&self, step: &Step) -> Vec<(&'static str, World)> {
            let mut next = Vec::new();
            let read = || Event::Read {
                held: self.cred.clone(),
                ambient: self.ambient,
            };
            for c in 0..CREWS {
                match &self.crews[c] {
                    Request::Idle => next.push(("Resolve", self.clone().step(c, step, read()))),
                    Request::Waiting => {
                        if self.lock.is_none() {
                            let mut world = self.clone();
                            world.lock = Some(c);
                            next.push(("Acquire", world.step(c, step, Event::Locked)));
                        }
                    }
                    Request::Holding => next.push(("Recheck", self.clone().step(c, step, read()))),
                    Request::Exchanging(token) => {
                        let failed = Event::Exchanged(Err(()));
                        next.push(("RefreshFails", self.clone().step(c, step, failed.clone())));
                        if *token == self.valid && self.issued < MAX_GEN {
                            let mut world = self.clone();
                            let token = world.issue();
                            let mut lost = world.clone();
                            lost.lost = true;
                            next.push(("Rotate", world.step(c, step, Event::Exchanged(Ok(token)))));
                            next.push(("ReplyLost", lost.step(c, step, failed)));
                        }
                    }
                    Request::Persisting(token) => {
                        let mut world = self.clone();
                        world.cred = Held::OAuth {
                            token: *token,
                            fresh: true,
                        };
                        next.push(("Persist", world.step(c, step, Event::Persisted)));
                    }
                    Request::Ready(_) | Request::Refused(_) => {
                        let mut world = self.clone();
                        world.crews[c] = Request::Idle;
                        next.push(("Send", world));
                    }
                }
                if self.crews[c] == Request::Waiting || self.crews[c].holds_lock() {
                    let mut world = self.clone();
                    world.lost |= matches!(self.crews[c], Request::Persisting(_));
                    world.crews[c] = Request::Idle;
                    world.lock = self.lock.filter(|&holder| holder != c);
                    next.push(("Crash", world));
                }
            }
            if self.lock.is_none() {
                if self.issued < MAX_GEN {
                    let mut world = self.clone();
                    world.cred = Held::OAuth {
                        token: world.issue(),
                        fresh: true,
                    };
                    (world.signed_in, world.lost) = (true, false);
                    next.push(("Login", world));
                }
                if self.cred != Held::Key(()) {
                    let mut world = self.clone();
                    world.cred = Held::Key(());
                    world.signed_in = true;
                    next.push(("SetKey", world));
                }
                if self.cred != Held::Nothing {
                    let mut world = self.clone();
                    world.cred = Held::Nothing;
                    world.signed_in = false;
                    next.push(("Logout", world));
                }
            }
            if let Held::OAuth { token, fresh: true } = self.cred {
                let mut world = self.clone();
                world.cred = Held::OAuth {
                    token,
                    fresh: false,
                };
                next.push(("Expire", world));
            }
            next
        }

        /// The state as one line, as TLC's dump is rewritten to get the digests above.
        fn line(&self) -> String {
            let flag = |b: bool| if b { "T" } else { "F" };
            let join = |part: &dyn Fn(&Crew) -> String| {
                let parts: Vec<String> = self.crews.iter().map(part).collect();
                parts.join(",")
            };
            let cred = match self.cred {
                Held::Nothing => "none/0/F".to_owned(),
                Held::Key(()) => "key/0/T".to_owned(),
                Held::OAuth { token, fresh } => format!("oauth/{token}/{}", flag(fresh)),
            };
            format!(
                "cred={cred} ambient={} valid={} issued={} lock={} pc={} got={} using={} signedIn={} lost={}",
                flag(self.ambient),
                self.valid,
                self.issued,
                self.lock
                    .map_or("Nobody".to_owned(), |c| format!("c{}", c + 1)),
                join(&|crew| {
                    match crew {
                        Request::Idle => "idle",
                        Request::Waiting => "waiting",
                        Request::Holding => "holding",
                        Request::Exchanging(_) => "exchanging",
                        Request::Persisting(_) => "persisting",
                        Request::Ready(_) => "ready",
                        Request::Refused(_) => "refused",
                    }
                    .to_owned()
                }),
                join(&|crew| match crew {
                    Request::Persisting(token) => token.to_string(),
                    _ => "0".to_owned(),
                }),
                join(&|crew| {
                    let (source, generation) = using(crew);
                    format!("{source}/{generation}")
                }),
                flag(self.signed_in),
                flag(self.lost),
            )
        }

        fn broken_invariant(&self) -> Option<&'static str> {
            let one_refresh = self
                .crews
                .iter()
                .enumerate()
                .all(|(c, crew)| !crew.holds_lock() || self.lock == Some(c));
            let persisting = self
                .crews
                .iter()
                .any(|crew| matches!(crew, Request::Persisting(_)));
            let stored_is_valid = match self.cred {
                Held::OAuth { token, .. } => self.lost || persisting || token == self.valid,
                _ => true,
            };
            let logout_sticks = self.signed_in || self.cred == Held::Nothing;
            [
                ("OneRefresh", one_refresh),
                ("StoredIsValid", stored_is_valid),
                ("LogoutSticks", logout_sticks),
            ]
            .into_iter()
            .find_map(|(name, holds)| (!holds).then_some(name))
        }

        fn broken_step(&self, after: &World) -> Option<&'static str> {
            for (old, new) in self.crews.iter().zip(&after.crews) {
                let (source, generation) = using(new);
                let took = |kind| source == kind && using(old).0 != kind;
                if took("ambient") && self.cred != Held::Nothing {
                    return Some("StoredOwnsProvider");
                }
                let stored = Held::OAuth {
                    token: generation,
                    fresh: true,
                };
                if took("oauth") && after.cred != stored {
                    return Some("OnlyFreshIsUsed");
                }
                let exchanging = |crew: &Crew| matches!(crew, Request::Exchanging(_));
                if exchanging(new)
                    && !exchanging(old)
                    && !matches!(self.cred, Held::OAuth { fresh: false, .. })
                {
                    return Some("RefreshOnlyStale");
                }
            }
            None
        }
    }

    struct Graph {
        states: BTreeSet<String>,
        edges: BTreeSet<String>,
        depth: usize,
    }

    fn explore(step: &Step) -> Result<Graph, &'static str> {
        let init = [World::new(false), World::new(true)];
        let mut graph = Graph {
            states: init.iter().map(World::line).collect(),
            edges: BTreeSet::new(),
            depth: 0,
        };
        let mut seen: HashSet<World> = init.iter().cloned().collect();
        let mut queue: VecDeque<(World, usize)> = init.into_iter().map(|w| (w, 1)).collect();
        while let Some((world, depth)) = queue.pop_front() {
            graph.depth = depth;
            for (action, after) in world.successors(step) {
                if let Some(broken) = after.broken_invariant().or(world.broken_step(&after)) {
                    return Err(broken);
                }
                graph
                    .edges
                    .insert(format!("{} -{action}-> {}", world.line(), after.line()));
                if seen.insert(after.clone()) {
                    graph.states.insert(after.line());
                    queue.push_back((after, depth + 1));
                }
            }
        }
        Ok(graph)
    }

    fn sha256(lines: &BTreeSet<String>) -> String {
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        digest(&SHA256, text.as_bytes())
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    #[test]
    fn requests_reach_exactly_the_state_graph_tlc_reaches() {
        let graph = explore(&Request::next).expect("every property holds");
        assert_eq!(graph.states.len(), STATES);
        assert_eq!(graph.edges.len(), EDGES);
        assert_eq!(graph.depth, DEPTH);
        assert_eq!(sha256(&graph.states), STATE_DIGEST);
        assert_eq!(sha256(&graph.edges), EDGE_DIGEST);
    }

    /// The properties bite: each broken machine trips the one it breaks.
    #[test]
    fn broken_machines_are_caught() {
        let refreshes_without_looking = |crew: Crew, event: Happening| match (&crew, &event) {
            (
                Request::Holding,
                Event::Read {
                    held: Held::OAuth { token, .. },
                    ..
                },
            ) => Some(Request::Exchanging(*token)),
            _ => crew.next(event),
        };
        let uses_the_stale_token = |crew: Crew, event: Happening| match (&crew, &event) {
            (
                Request::Idle,
                Event::Read {
                    held: Held::OAuth { token, .. },
                    ..
                },
            ) => Some(Request::Ready(Found::Token(*token))),
            _ => crew.next(event),
        };
        let falls_back = |crew: Crew, event: Happening| match (&crew, &event) {
            (Request::Exchanging(_), Event::Exchanged(Err(()))) => {
                Some(Request::Ready(Found::Ambient))
            }
            _ => crew.next(event),
        };
        let forgets_to_store = |crew: Crew, event: Happening| match (&crew, &event) {
            (Request::Exchanging(_), Event::Exchanged(Ok(token))) => {
                Some(Request::Ready(Found::Token(*token)))
            }
            _ => crew.next(event),
        };
        let mutants: [(&Step, &str); 4] = [
            (&refreshes_without_looking, "RefreshOnlyStale"),
            (&uses_the_stale_token, "OnlyFreshIsUsed"),
            (&falls_back, "StoredOwnsProvider"),
            (&forgets_to_store, "StoredIsValid"),
        ];
        for (mutant, property) in mutants {
            assert_eq!(explore(mutant).err(), Some(property));
        }
    }
}
