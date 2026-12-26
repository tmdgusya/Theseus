//! The folder work is in: what a file there is called, which files are not to be read out, and
//! which of them changed while a command ran (`spec/Changes.tla`).

use std::collections::HashSet;
use std::fs::Metadata;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ignore::{DirEntry, WalkBuilder};
use theseus_ledger::{Ledger, LeftOut, Look, content_hash, files};

/// Most of a file whose lines are kept, in bytes.
pub const TEXT: u64 = 256 * 1024;
/// Most files one look names.
const NAMED: usize = 200;
/// Longest a look takes: a command waits for it.
const LOOKING: Duration = Duration::from_millis(500);
/// The clock that stamps files runs behind the one that is asked for the time, by a tick.
const TICK: Duration = Duration::from_millis(20);
/// Never looked into, whether or not git is told to leave them out: git's and Theseus's own files,
/// and what tools fetch or build.
const SKIPPED: [&str; 7] = [
    ".git",
    ".theseus",
    "node_modules",
    "target",
    ".venv",
    "__pycache__",
    ".cache",
];

/// `path` in `folder` without `.` and `..`, whole.
fn whole(folder: &Path, path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in folder.join(path).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// What the file at `path` is called: from `folder` when it is in there, or whole.
pub fn called(folder: &Path, path: &Path) -> String {
    let path = whole(folder, path);
    let near = path.strip_prefix(folder).unwrap_or(&path);
    near.to_string_lossy().into_owned()
}

/// Whether a file called this may hold keys or passwords. Its name is told, what is in it never.
pub fn secret(path: &Path) -> bool {
    let folders = [".ssh", ".aws", ".gnupg", ".kube"];
    if path.iter().any(|part| folders.iter().any(|f| part == *f)) {
        return true;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.to_lowercase();
    // `.env.example` is there to be read
    let example = [".example", ".sample", ".template", ".dist", ".pub"];
    if example.iter().any(|e| name.ends_with(e)) {
        return false;
    }
    let ends = [
        ".env",
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".kdbx",
        ".tfvars",
        ".ppk",
    ];
    let words = [
        ".env",
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
        "credentials",
        "secret",
        "secrets",
        "service-account",
        "service_account",
    ];
    let exact = [
        ".netrc",
        "_netrc",
        ".npmrc",
        ".pypirc",
        ".pgpass",
        ".git-credentials",
        ".htpasswd",
        ".envrc",
        "auth.json",
        "token.json",
        "tokens.json",
    ];
    let begins = |word: &str| {
        let rest = name.strip_prefix(word);
        rest.is_some_and(|r| r.is_empty() || r.starts_with(['.', '-', '_']))
    };
    ends.iter().any(|e| name.ends_with(e))
        || words.iter().any(|w| begins(w))
        || exact.contains(&name.as_str())
}

/// Why the lines of a file are not kept, by its name and what goes into it.
pub fn left_out(path: &Path, was: u64, becomes: &str) -> Option<LeftOut> {
    // a link is as secret as what it leads to
    if secret(path) || path.canonicalize().is_ok_and(|p| secret(&p)) {
        Some(LeftOut::Secret)
    } else if becomes.contains('\0') {
        Some(LeftOut::Binary)
    } else if was.max(becomes.len() as u64) > TEXT {
        Some(LeftOut::Big)
    } else {
        None
    }
}

/// When a file last changed, its name and rights included where the system says so.
#[cfg(unix)]
fn changed(meta: &Metadata) -> Option<Duration> {
    use std::os::unix::fs::MetadataExt;
    let secs = u64::try_from(meta.ctime()).ok()?;
    Some(Duration::new(secs, u32::try_from(meta.ctime_nsec()).ok()?))
}

#[cfg(not(unix))]
fn changed(meta: &Metadata) -> Option<Duration> {
    meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()
}

/// Whether what stands in the file is what a recorded call put there: then it is known whose.
/// `None`: that cannot be told, for the file is long, or what was put there is not kept.
fn known(ledger: &Ledger, name: &str, path: &Path, meta: &Metadata) -> Option<bool> {
    let put = ledger.last_put(name).ok()??;
    // a file too long to be kept as text was still written by the call, if it is the same
    let short = meta.len() <= 64 * TEXT;
    short.then(|| files::read(path).is_ok_and(|bytes| content_hash(&bytes) == put))
}

/// None of the files that tell what git leaves out in `dir` leads to the ledger. What walks a
/// folder opens them by itself.
fn told_apart(dir: &Path) -> bool {
    let line = |file: &Path| {
        let text = files::read_to_string(file).unwrap_or_default();
        text.lines().next().unwrap_or_default().to_owned()
    };
    let mut read = vec![
        dir.join(".ignore"),
        dir.join(".gitignore"),
        dir.join(".git"),
    ];
    // a worktree's `.git` is a file that names the folder of its records
    let mut git = dir.join(".git");
    if git.is_file()
        && let Some(own) = line(&git).strip_prefix("gitdir: ")
    {
        let common = Path::new(own).join("commondir");
        git = Path::new(own).join(line(&common));
        read.push(common);
    }
    read.push(git.join("info/exclude"));
    !read.iter().any(|file| files::is_ledger(file))
}

/// The files of `folder`. Those git is told to leave out are not looked at.
fn walk(folder: &Path) -> impl Iterator<Item = DirEntry> {
    let told = folder.ancestors().all(told_apart);
    WalkBuilder::new(folder)
        .standard_filters(told)
        .hidden(false)
        .require_git(false)
        .git_global(false)
        .filter_entry(|e| {
            let dir = e.file_type().is_some_and(|t| t.is_dir());
            !SKIPPED.iter().any(|s| e.file_name() == *s) && (!dir || told_apart(e.path()))
        })
        .build()
        // one that went meanwhile, or cannot be read, tells nothing
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_some_and(|t| !t.is_dir()))
}

/// The folder as it is before a command runs (Changes.tla `CommandRun`).
pub struct Before {
    began: SystemTime,
    files: HashSet<PathBuf>,
    cut: bool,
}

impl Before {
    pub fn of(folder: &Path) -> Before {
        let until = Instant::now() + LOOKING / 2;
        let (mut files, mut cut) = (HashSet::new(), false);
        for entry in walk(folder) {
            if Instant::now() > until {
                cut = true;
                break;
            }
            files.insert(entry.into_path());
        }
        Before {
            began: SystemTime::now(),
            files,
            cut,
        }
    }

    /// The files of `folder` that changed or went since, but for those whose change is on record
    /// (Changes.tla `CommandBack`).
    pub fn look(mut self, ledger: &Ledger, folder: &Path) -> Look {
        let began = self.began.duration_since(UNIX_EPOCH).unwrap_or_default();
        let since = began.saturating_sub(TICK);
        let mut until = Instant::now() + LOOKING;
        let mut out = Look {
            cut: self.cut,
            ..Look::default()
        };
        for entry in walk(folder) {
            if Instant::now() > until {
                out.cut = true;
                break;
            }
            self.files.remove(entry.path());
            let Ok(meta) = entry.metadata() else { continue };
            let Some(at) = changed(&meta) else { continue };
            // a file system that keeps whole seconds only
            let late = match at.subsec_nanos() {
                0 => at.as_secs() >= since.as_secs(),
                _ => at >= since,
            };
            if !late {
                continue;
            }
            let name = called(folder, entry.path());
            // Stamped before the command began, and a call wrote it just then. The clock of the
            // stamps goes in steps, so the command may have changed it within the same one: where
            // the text can tell, it does.
            let before = || {
                let millis = i64::try_from(since.as_millis()).unwrap_or(i64::MAX);
                at < began && ledger.put_since(&name, millis).unwrap_or(false)
            };
            if own(&name) || known(ledger, &name, entry.path(), &meta).unwrap_or_else(before) {
                continue;
            }
            if ledger.is_own_file(entry.path()) {
                continue;
            }
            out.files.push(name);
        }
        until += LOOKING / 2;
        for path in self.files {
            if Instant::now() > until {
                out.cut = true;
                break;
            }
            // not met again is not gone yet: git may be told to leave it out now
            let gone = std::fs::symlink_metadata(&path)
                .is_err_and(|e| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory));
            let name = called(folder, &path);
            if gone && !own(&name) && !ledger.is_own_file(&path) {
                out.gone.push(name);
            }
        }
        out.gone.sort();
        out.files.sort();
        let all = out.count();
        out.gone.truncate(NAMED);
        out.files.truncate(NAMED - out.gone.len());
        out.more = all - out.count();
        out
    }
}

/// A file a call is just writing, before it gets its name.
fn own(name: &str) -> bool {
    name.contains(".theseus-") && name.ends_with(".tmp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_called_by_its_way_from_the_folder() {
        let folder = Path::new("/w/p");
        for (path, name) in [
            ("a.md", "a.md"),
            ("./b/../a.md", "a.md"),
            ("/w/p/b/c.md", "b/c.md"),
            ("../q/a.md", "/w/q/a.md"),
        ] {
            assert_eq!(called(folder, Path::new(path)), name);
        }
    }

    #[test]
    fn files_that_may_hold_secrets_are_known_by_name() {
        for name in [
            ".env",
            "x/.env.local",
            "prod.env",
            "k.PEM",
            "id_ed25519",
            "secrets.yaml",
            ".ssh/config",
            "example.key",
        ] {
            assert!(secret(Path::new(name)), "{name}");
        }
        for name in [
            ".env.example",
            "id_ed25519.pub",
            "env.rs",
            "keys.md",
            "secretary.md",
        ] {
            assert!(!secret(Path::new(name)), "{name}");
        }
    }
}
