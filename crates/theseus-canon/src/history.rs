//! What git remembers of a World: the commits that changed it, and what each one changed. Read
//! only, and bounded: git is stopped after [`PATIENCE`], and no answer is longer than its limit,
//! so a large repository costs a caller no more than that. Still, call it off a UI thread.
//!
//! Paths go in and come out relative to the World, whatever repository it sits in.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime};
use std::{fs, io, thread};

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

/// The git history of the World at `root`, which need not exist or be in a repository.
#[derive(Clone, Debug)]
pub struct History {
    root: PathBuf,
}

impl History {
    pub fn new(root: impl Into<PathBuf>) -> History {
        History { root: root.into() }
    }

    /// Where the repository stands now; `None` when the World is in none. Reads a few small files
    /// and runs nothing, so it can be asked often.
    pub fn head(&self) -> Option<Head> {
        let dir = git_dir(&self.root)?;
        let common = fs::read_to_string(dir.join("commondir"))
            .map_or_else(|_| dir.clone(), |to| dir.join(to.trim()));
        let head = fs::read_to_string(dir.join("HEAD")).ok()?;
        let at = head.strip_prefix("ref: ").and_then(|name| {
            [&dir, &common]
                .iter()
                .find_map(|d| fs::read_to_string(d.join(name.trim())).ok())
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
        let list: Vec<Commit> = records.into_iter().filter_map(commit).collect();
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
        let mut child = Command::new("git")
            .args(["--no-optional-locks", "--literal-pathspecs"])
            .args(["-c", "core.quotePath=false", "-C"])
            .arg(&self.root)
            .args(args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => Error::Git("is not installed".into()),
                _ => e.into(),
            })?;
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
                let _ = child.kill();
                (rx.recv().unwrap_or_default(), false)
            }
        };
        if out.len() as u64 > max {
            let _ = child.kill();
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
                _ => Error::Git(format!("{what}: {}", said.trim())),
            });
        }
        Ok((String::from_utf8_lossy(&out).into_owned(), whole))
    }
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
    })
}

/// The git directory `root` belongs to, found as git finds it: the nearest `.git` upward, a
/// directory or (in a linked worktree) a file that names one.
fn git_dir(root: &Path) -> Option<PathBuf> {
    root.canonicalize().ok()?.ancestors().find_map(|dir| {
        let dot = dir.join(".git");
        let at = match fs::read_to_string(&dot) {
            Ok(file) => dir.join(file.strip_prefix("gitdir:")?.trim()),
            Err(_) => dot,
        };
        at.join("HEAD").is_file().then_some(at)
    })
}
