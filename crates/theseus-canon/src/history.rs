//! What git remembers of a World: the commits that changed it, and what each one changed. Read
//! only, and bounded: git is stopped after [`PATIENCE`], and no answer is longer than its limit,
//! so a large repository costs a caller no more than that. Still, call it off a UI thread.
//!
//! Paths go in and come out relative to the World, whatever repository it sits in.
//!
//! What is told of the past is told in the words of then: [`History::name`] says what a page was
//! called at a commit, and [`History::world`] gives the whole World as it stood. A commit never
//! changes, so both are read once.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, SystemTime};
use std::{fs, io, thread};

use theseus_lang::Phrase;
use theseus_ledger::files;
use theseus_shield::Shield;

use crate::bundle::{Bundle, Concept};
use crate::canon::Error;
use crate::git;
use crate::id::ConceptId;

/// How long one git command may take.
const PATIENCE: Duration = Duration::from_secs(10);
/// The most commits [`History::of`] gives.
const COMMITS: usize = 500;
/// The most bytes of a log, and of a diff.
const LOG_BYTES: u64 = 4 << 20;
const DIFF_BYTES: u64 = 512 << 10;
/// The most bytes of the pages read in one go, and how many pages that are.
const PAGES_BYTES: u64 = 16 << 20;
const PAGES: usize = 1_000;
/// Worlds of the past that are kept in memory.
const WORLDS: usize = 32;

/// A commit that changed the World.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    /// When it was made, ISO 8601 with its author's own offset.
    pub date: String,
    pub author: String,
    pub subject: String,
    /// The files it changed, of those asked about. A rename gives the old path, then the new.
    pub paths: Vec<String>,
    /// What the pages that `subject` names were called in this commit, by their paths. One that it
    /// removed: before that.
    pub titles: BTreeMap<String, String>,
}

impl Commit {
    /// `date` in UTC, `YYYY-MM-DDTHH:MM:SSZ`, which compares with ledger times as text.
    pub fn utc(&self) -> Option<String> {
        let at = chrono::DateTime::parse_from_rfc3339(&self.date).ok()?;
        Some(at.to_utc().format("%Y-%m-%dT%H:%M:%SZ").to_string())
    }
}

/// Commits, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commits {
    pub list: Vec<Commit>,
    /// There may be older ones: a limit was reached.
    pub more: bool,
}

/// What a commit changed, as `git show` writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diff {
    pub text: String,
    /// It is longer than this: a limit was reached.
    pub cut: bool,
}

/// Where a repository stands. Two that are equal have the same history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    dir: PathBuf,
    head: String,
    at: Option<String>,
    packed: [Option<SystemTime>; 2],
}

impl Head {
    /// The branch that is checked out; `None`: none is.
    pub fn branch(&self) -> Option<&str> {
        self.head.trim().strip_prefix("ref: refs/heads/")
    }
}

/// The titles of pages, by commit and path.
type Names = HashMap<(String, String), Option<String>>;

/// The git history of the World at `root`, which need not exist or be in a repository.
#[derive(Clone, Debug)]
pub struct History {
    root: PathBuf,
    /// Clones share what one has read.
    names: Arc<Mutex<Names>>,
    worlds: Arc<Mutex<HashMap<String, Arc<Bundle>>>>,
}

impl History {
    pub fn new(root: impl Into<PathBuf>) -> History {
        History {
            root: root.into(),
            names: Arc::default(),
            worlds: Arc::default(),
        }
    }

    /// What the page `path` was called in `commit`, or right before it when that commit removed it.
    /// `None`: it was no page with a title, or git cannot say.
    pub fn name(&self, commit: &str, path: &str) -> Option<String> {
        self.names(&[(commit, path)]).pop()?
    }

    /// [`History::name`] of each.
    pub fn names(&self, asked: &[(&str, &str)]) -> Vec<Option<String>> {
        let key = |(commit, path): &(&str, &str)| ((*commit).to_owned(), (*path).to_owned());
        let known = |asked: &(&str, &str)| lock(&self.names).get(&key(asked)).cloned();
        let new: BTreeSet<&(&str, &str)> = asked.iter().filter(|a| known(a).is_none()).collect();
        let new: Vec<_> = new.into_iter().collect();
        for some in new.chunks(PAGES) {
            let at = |back: &str| {
                some.iter()
                    .map(|(c, p)| format!("{c}{back}:./{p}"))
                    .collect()
            };
            let (then, before): (Vec<String>, Vec<String>) = (at(""), at("^"));
            let Ok(then) = self.pages(&then) else {
                break;
            };
            let gone = then.iter().any(Option::is_none);
            let before = match gone.then(|| self.pages(&before)) {
                Some(Err(_)) => break,
                Some(Ok(before)) => before,
                None => Vec::new(),
            };
            for (i, (asked, text)) in some.iter().zip(then).enumerate() {
                let text = text.or_else(|| before.get(i).cloned().flatten());
                let title = text.and_then(|text| {
                    let id = ConceptId::new(asked.1).ok()?;
                    Concept::parse(&id, &text)?.title
                });
                lock(&self.names).insert(key(asked), title);
            }
        }
        asked.iter().map(|a| known(a).flatten()).collect()
    }

    /// The World as it stood at `commit`.
    pub fn world(&self, commit: &str) -> Result<Arc<Bundle>, Error> {
        if let Some(known) = lock(&self.worlds).get(commit) {
            return Ok(known.clone());
        }
        let list = ["ls-tree", "-r", "-z", "--name-only", commit];
        let (list, whole) = self.git(&list, LOG_BYTES)?;
        let files: BTreeSet<ConceptId> = (list.split('\0'))
            .filter_map(|path| ConceptId::new(path).ok())
            .collect();
        let pages: Vec<_> = (files.iter())
            .filter(|id| id.as_str().ends_with(".md"))
            .cloned()
            .collect();
        let at: Vec<String> = pages.iter().map(|id| format!("{commit}:./{id}")).collect();
        let mut texts = BTreeMap::new();
        for (ids, at) in pages.chunks(PAGES).zip(at.chunks(PAGES)) {
            let read = ids.iter().zip(self.pages(at)?);
            texts.extend(read.filter_map(|(id, text)| Some((id.clone(), text?))));
        }
        if !whole || texts.len() < pages.len() {
            return Err(Error::Git(
                format!("git {commit} cannot be read whole").into(),
            ));
        }
        let world = Arc::new(Bundle::build(self.root.clone(), files, texts));
        let mut worlds = lock(&self.worlds);
        if worlds.len() >= WORLDS {
            worlds.clear();
        }
        worlds.insert(commit.to_owned(), world.clone());
        Ok(world)
    }

    /// The text of each `commit:./path`; `None` for one that is not there.
    fn pages(&self, asked: &[String]) -> Result<Vec<Option<String>>, Error> {
        // a line is one question
        let line = |a: &String| match a.contains('\n') {
            true => "\n".to_owned(),
            false => format!("{a}\n"),
        };
        let asked_for: String = asked.iter().map(line).collect();
        let (out, _) = self.run(&["cat-file", "--batch"], PAGES_BYTES, asked_for)?;
        let mut left = out.as_slice();
        let mut found = Vec::new();
        while found.len() < asked.len() {
            let Some(end) = left.iter().position(|b| *b == b'\n') else {
                return Err(Error::Git("git cat-file: it stopped early".into()));
            };
            let head = String::from_utf8_lossy(&left[..end]).into_owned();
            left = &left[end + 1..];
            // `<object> blob <size>`; anything else is `<what was asked> missing`
            let mut words = head.rsplitn(3, ' ');
            let size = words.next().and_then(|n| n.parse::<usize>().ok());
            let Some(size) = size.filter(|_| words.next().is_some_and(|w| w != "missing")) else {
                found.push(None);
                continue;
            };
            let Some(text) = left.get(..size) else {
                return Err(Error::Git("git cat-file: it stopped early".into()));
            };
            found.push(String::from_utf8(text.to_vec()).ok());
            left = left.get(size + 1..).unwrap_or_default();
        }
        Ok(found)
    }

    /// Where the repository stands now; `None` when the World is in none. Reads a few small files
    /// and runs nothing, so it can be asked often.
    pub fn head(&self) -> Option<Head> {
        let dir = git_dir(&self.root)?;
        let common = files::read_to_string(dir.join("commondir"))
            .map_or_else(|_| dir.clone(), |to| dir.join(to.trim()));
        let head = files::read_to_string(dir.join("HEAD")).ok()?;
        let at = head.strip_prefix("ref: ").and_then(|name| {
            [&dir, &common]
                .iter()
                .find_map(|d| files::read_to_string(d.join(name.trim())).ok())
        });
        let time = |file: &str| fs::metadata(common.join(file)).ok()?.modified().ok();
        Some(Head {
            packed: [time("packed-refs"), time("reftable/tables.list")],
            dir,
            head,
            at,
        })
    }

    /// The commits that changed `id`, following renames.
    pub fn of(&self, id: &ConceptId) -> Result<Commits, Error> {
        self.log(COMMITS, &["--follow", "--", id.as_str()])
    }

    /// The commits that changed anything in the World, at most `limit`.
    pub fn recent(&self, limit: usize) -> Result<Commits, Error> {
        self.log(limit, &["--", "."])
    }

    /// What `commit` changed in the World, or of `paths` alone when there are any.
    pub fn diff(&self, commit: &str, paths: &[String]) -> Result<Diff, Error> {
        let mut args = vec![
            "show",
            "--format=",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "-M",
            "--relative",
            commit,
            "--",
        ];
        if paths.is_empty() {
            args.push(".");
        }
        args.extend(paths.iter().map(String::as_str));
        let (text, whole) = self.git(&args, DIFF_BYTES)?;
        Ok(Diff { text, cut: !whole })
    }

    /// The commit that is checked out; `None` when the World is in no repository, or in one without
    /// a commit.
    pub fn commit(&self) -> Option<String> {
        let (id, _) = self.git(&["rev-parse", "--verify", "HEAD"], 128).ok()?;
        Some(id.trim().to_owned()).filter(|id| !id.is_empty())
    }

    fn log(&self, limit: usize, which: &[&str]) -> Result<Commits, Error> {
        let max = format!("--max-count={limit}");
        let mut args = vec![
            "log",
            "--format=%x1e%H%x1f%aI%x1f%an%x1f%s",
            "--no-color",
            "--no-ext-diff",
            "--name-status",
            "-M",
            "--relative",
            &max,
        ];
        args.extend(which);
        let (text, whole) = match self.git(&args, LOG_BYTES) {
            // a repository without a commit yet has no history, which is no failure
            Err(_) if self.unborn() => return Ok(Commits::default()),
            read => read?,
        };
        let mut records: Vec<&str> = text.split('\x1e').skip(1).collect();
        if !whole {
            records.pop();
        }
        let mut list: Vec<Commit> = records.into_iter().filter_map(commit).collect();
        let named = |c: &Commit| -> Vec<String> {
            let paths = c.paths.iter();
            let named = paths.filter(|p| p.ends_with(".md") && c.subject.contains(p.as_str()));
            named.cloned().collect()
        };
        let named: Vec<Vec<String>> = list.iter().map(named).collect();
        let all = list.iter().zip(&named);
        let all: Vec<(&str, &str)> = all
            .flat_map(|(c, paths)| paths.iter().map(|p| (c.hash.as_str(), p.as_str())))
            .collect();
        let mut titles = self.names(&all).into_iter();
        for (commit, paths) in list.iter_mut().zip(named) {
            let titled = paths.into_iter().zip(titles.by_ref());
            commit.titles = titled.filter_map(|(p, t)| Some((p, t?))).collect();
        }
        Ok(Commits {
            more: !whole || list.len() == limit,
            list,
        })
    }

    fn unborn(&self) -> bool {
        self.git(&["rev-parse", "--git-dir"], 4096).is_ok()
            && self
                .git(&["rev-parse", "--quiet", "--verify", "HEAD"], 4096)
                .is_err()
    }

    /// Runs git in the World. `false`: it was stopped, and the text is only a beginning.
    fn git(&self, args: &[&str], max: u64) -> Result<(String, bool), Error> {
        let (out, whole) = self.run(args, max, String::new())?;
        Ok((String::from_utf8_lossy(&out).into_owned(), whole))
    }

    /// The same, with `asked` on its standard input.
    fn run(&self, args: &[&str], max: u64, asked: String) -> Result<(Vec<u8>, bool), Error> {
        let mut child = Shield::ours()
            .git()
            .args(["--no-optional-locks", "--literal-pathspecs"])
            .args(["-c", "core.quotePath=false", "-C"])
            .arg(&self.root)
            .args(args)
            .env("LC_ALL", "C")
            .stdin(if asked.is_empty() {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => Error::Git(Phrase::of(|l| l.git.not_installed).into()),
                _ => e.into(),
            })?;
        if let Some(mut stdin) = child.stdin.take() {
            // it answers while it is still being asked
            thread::spawn(move || stdin.write_all(asked.as_bytes()));
        }
        let stdout = child.stdout.take();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(stdout) = stdout {
                let _ = stdout.take(max + 1).read_to_end(&mut out);
            }
            let _ = tx.send(out);
        });
        let (mut out, mut whole) = match rx.recv_timeout(PATIENCE) {
            Ok(out) => (out, true),
            Err(_) => {
                theseus_shield::kill(&mut child);
                (rx.recv().unwrap_or_default(), false)
            }
        };
        if out.len() as u64 > max {
            theseus_shield::kill(&mut child);
            out.truncate(max as usize);
            whole = false;
        }
        let mut said = String::new();
        if let Some(stderr) = child.stderr.take() {
            let _ = stderr.take(4096).read_to_string(&mut said);
        }
        let status = child.wait()?;
        if whole && !status.success() {
            let what = args.first().unwrap_or(&"");
            return Err(match git::failed(what, &said) {
                halted @ Error::Halted(_) => halted,
                _ => Error::Git(format!("git {what}: {}", said.trim()).into()),
            });
        }
        Ok((out, whole))
    }
}

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One record of [`History::log`]: the format's fields, then a line for each file.
fn commit(record: &str) -> Option<Commit> {
    let mut lines = record.lines();
    let mut fields = lines.next()?.splitn(4, '\x1f').map(str::to_owned);
    let (hash, date, author, subject) = (
        fields.next()?,
        fields.next()?,
        fields.next()?,
        fields.next()?,
    );
    // `M\tpath`, or `R090\told\tnew`
    let paths = lines
        .flat_map(|l| l.split('\t').skip(1))
        .map(str::to_owned)
        .collect();
    Some(Commit {
        hash,
        date,
        author,
        subject,
        paths,
        titles: BTreeMap::new(),
    })
}

/// The git directory `root` belongs to, found as git finds it: the nearest `.git` upward, a
/// directory or (in a linked worktree) a file that names one.
fn git_dir(root: &Path) -> Option<PathBuf> {
    root.canonicalize().ok()?.ancestors().find_map(|dir| {
        let dot = dir.join(".git");
        let at = match files::read_to_string(&dot) {
            Ok(file) => dir.join(file.strip_prefix("gitdir:")?.trim()),
            Err(_) => dot,
        };
        at.join("HEAD").is_file().then_some(at)
    })
}
