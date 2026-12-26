//! The bridge's side of [`Connector`]: the roster the TUI shows, and the background jobs of
//! `/models`. A job runs on a thread of its own, so neither the network nor the credential lock
//! ever holds up a key press, and the roster is kept by another, which looks again every second:
//! another terminal may sign in or out, and the user may edit `models.toml`.

use std::collections::BTreeMap;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use theseus_ai::{Auth, CancellationToken, ProviderId, Secret, SignInEvent};
use theseus_crew::{Setup, talk};
use theseus_lang::Phrase;
use theseus_tui::{Alias, Blocked, Heard, Hidden, Job, Model, Provider, Question, Reply, Roster};
use tokio::sync::oneshot;

use super::{ALIASES, Connector, provider, ready, takes_key};
use crate::lock;

const LOOK: Duration = Duration::from_secs(1);
/// How often a server on this machine is knocked at, and how long it has to open.
const KNOCK: Duration = Duration::from_secs(3);
const OPENS: Duration = Duration::from_millis(300);

/// The jobs and the roster. Dropping it stops the one that looks.
pub struct Desk {
    shared: Arc<Shared>,
    running: Option<Running>,
    _open: [mpsc::Sender<()>; 2],
}

struct Shared {
    connector: Arc<Connector>,
    setup: Setup,
    world: PathBuf,
    /// The one model the bridge was given (`--model`).
    model: Option<String>,
    /// The roster last published, and whether the TUI has yet to see it.
    roster: Mutex<(Arc<Roster>, bool)>,
    /// Held while a roster is made and published, so an older one never replaces a newer.
    publishing: Mutex<()>,
    heard: Mutex<Vec<(Job, Heard)>>,
    /// Where the answer to the last question goes.
    answer: Mutex<Option<(Job, oneshot::Sender<String>)>>,
    /// Whether the server at each address of this machine opened when last knocked at.
    opens: Mutex<BTreeMap<String, bool>>,
}

struct Running {
    job: Job,
    cancel: CancellationToken,
    thread: JoinHandle<()>,
}

impl Desk {
    /// `setup` and `model` say what Theseus answers with.
    pub fn new(
        connector: Arc<Connector>,
        setup: Setup,
        world: PathBuf,
        model: Option<String>,
    ) -> Desk {
        let shared = Arc::new(Shared {
            connector,
            setup,
            world,
            model,
            roster: Mutex::default(),
            publishing: Mutex::default(),
            heard: Mutex::default(),
            answer: Mutex::default(),
            opens: Mutex::default(),
        });
        // on a thread of its own: a server that does not open holds up neither screen nor roster
        let (open, closed) = mpsc::channel::<()>();
        let (knocks, over) = mpsc::channel::<()>();
        let knocking = shared.clone();
        thread::spawn(move || {
            loop {
                knocking.knock();
                if over.recv_timeout(KNOCK) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        });
        let looking = shared.clone();
        thread::spawn(move || {
            loop {
                // from a folder that is gone every model would look lost
                if std::env::current_dir().is_ok() {
                    looking.publish();
                }
                if closed.recv_timeout(LOOK) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        });
        Desk {
            shared,
            running: None,
            _open: [open, knocks],
        }
    }

    /// The roster, if it changed since the last call.
    pub fn roster(&self) -> Option<Arc<Roster>> {
        let mut roster = lock(&self.shared.roster);
        std::mem::take(&mut roster.1).then(|| roster.0.clone())
    }

    pub fn heard(&self) -> Vec<(Job, Heard)> {
        std::mem::take(&mut *lock(&self.shared.heard))
    }

    /// Starts `work` once the job before it is gone, so that no two ever run at once.
    fn start<W>(&mut self, job: Job, work: W)
    where
        W: AsyncFnOnce(&Arc<Shared>, &CancellationToken) -> Heard + Send + 'static,
    {
        let before = self.running.take();
        let cancel = CancellationToken::new();
        let (shared, cancelled) = (self.shared.clone(), cancel.clone());
        let thread = thread::spawn(move || {
            if let Some(before) = before {
                before.cancel.cancel();
                let _ = before.thread.join();
            }
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime starts");
            let ended = runtime.block_on(work(&shared, &cancelled));
            // Whoever hears the outcome finds it in the roster.
            shared.publish();
            lock(&shared.heard).push((job, ended));
        });
        self.running = Some(Running {
            job,
            cancel,
            thread,
        });
    }

    pub fn sign_in(&mut self, job: Job, id: &str) {
        let id = id.to_owned();
        self.start(job, async move |shared: &Arc<Shared>, cancel: &_| {
            let connector = &shared.connector;
            let signing_in = async {
                let catalog = connector.catalog()?;
                let provider = provider(&catalog, &id)?;
                connector
                    .sign_in(provider, cancel, |event| shared.show(job, event))
                    .await
            };
            Heard::SignInEnded(signing_in.await)
        });
    }

    pub fn store_key(&mut self, job: Job, id: &str, key: Hidden, settings: Vec<(String, String)>) {
        let id = ProviderId(id.to_owned());
        let key = Secret::new(key.expose());
        self.start(job, async move |shared: &Arc<Shared>, cancel: &_| {
            let connector = &shared.connector;
            Heard::KeyStored(connector.store_key(&id, key, settings, cancel).await)
        });
    }

    pub fn answer(&self, job: Job, answer: Hidden) {
        let mut slot = lock(&self.shared.answer);
        if let Some((_, waiting)) = slot.take_if(|(asked, _)| *asked == job) {
            // The sign-in may have gone on without it.
            let _ = waiting.send(answer.expose().to_owned());
        }
    }

    pub fn cancel(&self, job: Job) {
        if let Some(running) = self.running.as_ref().filter(|running| running.job == job) {
            running.cancel.cancel();
        }
    }

    pub fn set_alias(&self, alias: &str, model: &str) -> Reply {
        let set = self
            .shared
            .connector
            .set_alias(alias, model)
            .map_err(|trouble| trouble.said())?;
        self.shared.publish();
        Ok(Phrase::of(|l| match &set[1..] {
            [] => l.connect.alias_is(&alias, &model),
            others => l.connect.both_jobs(&model, &alias, &others.join(", ")),
        }))
    }
}

impl Shared {
    fn show(&self, job: Job, event: SignInEvent) {
        let heard = match event {
            SignInEvent::Open { url } => Heard::Open { url },
            SignInEvent::Code { url, code, .. } => Heard::Code { url, code },
            SignInEvent::Notice { message } => Heard::Notice(message),
            SignInEvent::Ask { question, answer } => {
                *lock(&self.answer) = Some((job, answer));
                Heard::Asked(Question {
                    message: question.message,
                    options: question.options,
                    secret: question.secret,
                })
            }
        };
        lock(&self.heard).push((job, heard));
    }

    /// Knocks at every server of this machine that a provider without a key stands for, and shows
    /// what changed.
    fn knock(&self) {
        let catalog = self.connector.catalog().unwrap_or_default();
        let opens: BTreeMap<String, bool> = catalog
            .providers()
            .filter_map(here)
            .map(|at| {
                let open = at.to_socket_addrs().is_ok_and(|mut all| {
                    all.any(|addr| TcpStream::connect_timeout(&addr, OPENS).is_ok())
                });
                (at, open)
            })
            .collect();
        let news = {
            let mut known = lock(&self.opens);
            let news = *known != opens;
            *known = opens;
            news
        };
        if news {
            self.publish();
        }
    }

    fn publish(&self) {
        let _publishing = lock(&self.publishing);
        let new = self.look();
        let mut roster = lock(&self.roster);
        if *roster.0 != new {
            *roster = (Arc::new(new), true);
        }
    }

    fn look(&self) -> Roster {
        let connector = &self.connector;
        let mut roster = Roster {
            blocked: talk::ready(&self.setup, &self.world, self.model.as_deref())
                .err()
                .map(|e| Blocked {
                    why: e.why,
                    unset: e.no_model,
                }),
            ..Roster::default()
        };
        roster.only = self.model.as_ref().map(|name| Alias {
            name: String::new(),
            model: Some(name.clone()),
            trouble: (roster.blocked.as_ref())
                .and_then(|_| connector.trouble(name))
                .map(|trouble| trouble.words()),
        });
        let catalog = connector.catalog().unwrap_or_else(|why| {
            roster.unread = Some(why);
            Arc::default()
        });
        let others = catalog.aliases().keys().map(String::as_str);
        let others = others.filter(|alias| !ALIASES.contains(alias));
        for name in ALIASES.into_iter().chain(others) {
            roster.aliases.push(Alias {
                name: name.to_owned(),
                model: catalog.aliases().get(name).cloned(),
                trouble: connector.trouble(name).map(|trouble| trouble.words()),
            });
        }
        for provider in catalog.providers() {
            let standing = connector.standing(provider);
            // it needs no key, but it is ready only while it answers
            let open = here(provider).map(|at| lock(&self.opens).get(&at).copied());
            let (ready, standing) = match (standing, open) {
                (Ok(_), Some(Some(true))) => (true, Phrase::of(|l| l.connect.running)),
                (Ok(_), Some(Some(false))) => (false, Phrase::of(|l| l.connect.not_running)),
                (Ok(_), Some(None)) => (false, Phrase::of(|l| l.connect.looking)),
                (Ok(source), None) => (true, ready(&source)),
                (Err(lack), _) => (false, lack.words()),
            };
            roster.providers.push(Provider {
                id: provider.id.0.clone(),
                name: provider.name.clone(),
                ready,
                standing,
                key: takes_key(provider),
                sign_in: provider.endpoint.login.is_some(),
                settings: connector.keyring.settings(provider),
            });
        }
        roster
            .providers
            .sort_by_key(|p| (!p.ready, p.name.to_lowercase()));
        roster.models = catalog.models().map(row).collect();
        roster
    }
}

/// `host:port` of a provider that is a server on this machine and wants no key.
fn here(provider: &theseus_ai::Provider) -> Option<String> {
    let endpoint = &provider.endpoint;
    if endpoint.auth != Auth::None {
        return None;
    }
    let own = endpoint.base_url_env.as_ref().map(std::env::var);
    let url = own.and_then(Result::ok);
    let url = url.as_ref().unwrap_or(&endpoint.base_url);
    let (scheme, rest) = url.split_once("://")?;
    let at = rest.split(['/', '?']).next()?;
    let host = at.rsplit_once(':').map_or(at, |(host, _)| host);
    if !matches!(host, "localhost" | "[::1]") && !host.starts_with("127.") {
        return None;
    }
    Some(if at.len() > host.len() {
        at.to_owned()
    } else {
        let port = if scheme == "https" { 443 } else { 80 };
        format!("{at}:{port}")
    })
}

/// A model as a list shows it.
pub fn row(model: &theseus_ai::Model) -> Model {
    Model {
        provider: model.provider.0.clone(),
        id: model.id.clone(),
        name: model.name.clone(),
        context_window: model.context_window,
        price: super::price(model),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::time::Instant;

    use theseus_ai::Keyring;
    use theseus_host::ledger::PlankSet;

    use super::super::Trouble;
    use super::*;

    /// A desk on `home` alone. Its Radius gateway, which issues its own tokens, is on this machine.
    fn desk(home: &Path) -> Desk {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for socket in listener.incoming() {
                let mut socket = socket.unwrap();
                let mut request = [0; 8192];
                let n = socket.read(&mut request).unwrap();
                let body = if request[..n].starts_with(b"GET") {
                    r#"{"authorizationEndpoint": "https://sign.in/authorize"}"#
                } else {
                    r#"{"access_token": "a1", "refresh_token": "r1", "expires_in": 3600}"#
                };
                let head = "HTTP/1.1 200 OK\r\nconnection: close";
                let _ = write!(
                    socket,
                    "{head}\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let file = home.join("models.toml");
        std::fs::write(
            &file,
            format!("[providers.radius]\nbase_url = \"{address}/v1\"\n"),
        )
        .unwrap();
        let config = home.display().to_string();
        let keyring =
            Keyring::with_env(move |name| (name == "XDG_CONFIG_HOME").then(|| config.clone()));
        let connector = Arc::new(Connector::with(Some(file.clone()), keyring));
        let setup = Setup {
            standing: None,
            db: home.join("ledger.db"),
            catalog: Some(file),
            max_turns: None,
            planks: PlankSet::default(),
            observer: Arc::new(|_| {}),
            harbor: None,
            reach: Some(connector.reach(Trouble::on_the_bridge)),
            cancel: CancellationToken::new(),
            fleet: Default::default(),
            speaks: Default::default(),
        };
        let world = home.join("world");
        std::fs::create_dir(&world).unwrap();
        Desk::new(connector, setup, world, Some("deep".into()))
    }

    /// What the desk hears next, one at a time.
    struct Ear<'a>(&'a Desk, Vec<(Job, Heard)>);

    impl Ear<'_> {
        fn next(&mut self) -> (Job, Heard) {
            let deadline = Instant::now() + Duration::from_secs(30);
            while self.1.is_empty() {
                assert!(Instant::now() < deadline, "nothing heard in 30s");
                thread::sleep(Duration::from_millis(5));
                self.1 = self.0.heard();
            }
            self.1.remove(0)
        }
    }

    fn radius(desk: &Desk) -> Provider {
        let roster = lock(&desk.shared.roster).0.clone();
        let found = roster.providers.iter().find(|p| p.id == "radius");
        found.expect("the roster is published").clone()
    }

    #[test]
    fn a_sign_in_asks_shows_its_page_and_takes_the_pasted_address() {
        let home = tempfile::tempdir().unwrap();
        let mut desk = desk(home.path());
        desk.sign_in(1, "radius");
        let mut ear = Ear(&desk, Vec::new());
        let (1, Heard::Asked(how)) = ear.next() else {
            panic!("it asks how");
        };
        assert_eq!(how.options[0].0, "browser");
        desk.answer(7, Hidden::new("not this job's"));
        desk.answer(1, Hidden::new("browser"));
        let (1, Heard::Open { url }) = ear.next() else {
            panic!("it shows the page");
        };
        assert!(url.starts_with("https://sign.in/authorize?"), "{url}");
        let state = url.split("state=").nth(1).unwrap();
        let state = state.split('&').next().unwrap();
        assert!(matches!(ear.next(), (1, Heard::Asked(_))));
        desk.answer(
            1,
            Hidden::new(format!("http://127.0.0.1:1/?code=c&state={state}")),
        );
        assert_eq!(ear.next(), (1, Heard::SignInEnded(Ok(()))));
        // Whoever hears that finds it in the roster.
        let radius = radius(&desk);
        assert!(radius.ready, "{radius:?}");
        assert_eq!(radius.standing.en(), "ready · signed in");
    }

    #[test]
    fn a_cancelled_sign_in_ends_before_the_next_begins_and_stores_nothing() {
        let home = tempfile::tempdir().unwrap();
        let mut desk = desk(home.path());
        desk.sign_in(1, "radius");
        assert!(matches!(
            Ear(&desk, Vec::new()).next(),
            (1, Heard::Asked(_))
        ));
        desk.cancel(1);
        desk.sign_in(2, "radius");
        let mut ear = Ear(&desk, Vec::new());
        assert!(matches!(ear.next(), (1, Heard::SignInEnded(Err(_)))));
        assert!(matches!(ear.next(), (2, Heard::Asked(_))));
        assert!(!home.path().join("theseus/auth.json").exists());
    }

    #[test]
    fn a_held_credential_lock_holds_up_the_job_and_nobody_else() {
        let home = tempfile::tempdir().unwrap();
        let mut desk = desk(home.path());
        std::fs::create_dir(home.path().join("theseus")).unwrap();
        let held = std::fs::File::create(home.path().join("theseus/auth.lock")).unwrap();
        held.lock().unwrap();
        let at = Instant::now();
        desk.store_key(1, "radius", Hidden::new("k1"), Vec::new());
        assert!(at.elapsed() < Duration::from_secs(5), "it waited");
        // The roster is still kept while the job waits.
        let deadline = Instant::now() + Duration::from_secs(30);
        while desk.roster().is_none_or(|r| r.blocked.is_none()) {
            assert!(Instant::now() < deadline, "no roster in 30s");
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(100));
        assert_eq!(desk.heard(), []);
        desk.cancel(1);
        assert!(matches!(
            Ear(&desk, Vec::new()).next(),
            (1, Heard::KeyStored(Err(_)))
        ));

        desk.store_key(2, "radius", Hidden::new("k2"), Vec::new());
        held.unlock().unwrap();
        let mut ear = Ear(&desk, Vec::new());
        assert_eq!(ear.next(), (2, Heard::KeyStored(Ok(()))));
        assert!(radius(&desk).ready);
        // What another process does to the store is seen without being told.
        std::fs::remove_file(home.path().join("theseus/auth.json")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while radius(&desk).ready {
            assert!(Instant::now() < deadline, "still ready after 30s");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Ollama wants no key, which says nothing about whether it is there.
    #[test]
    fn a_server_of_this_machine_is_ready_only_while_it_answers() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let desk = desk(dir.path());
        let file = dir.path().join("models.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(
            &file,
            format!("{text}\n[providers.ollama]\nbase_url = \"http://{address}/v1\"\n"),
        )
        .unwrap();
        // the desk knocks and publishes by itself as well, so what it had read before may come last
        let becomes = |standing: &str| {
            let deadline = Instant::now() + Duration::from_secs(30);
            while Instant::now() < deadline {
                desk.shared.knock();
                desk.shared.publish();
                let roster = lock(&desk.shared.roster).0.clone();
                let found = roster.providers.iter().find(|p| p.id == "ollama");
                if found.is_some_and(|p| p.standing.en() == standing) {
                    return found.is_some_and(|p| p.ready);
                }
            }
            panic!("never {standing}");
        };
        assert!(becomes("ready · running here"));
        drop(listener);
        assert!(!becomes("not running here"));
    }
}
