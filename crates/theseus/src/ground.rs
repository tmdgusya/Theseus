//! What an open bridge stands on: the project's folder, the ledger's file, the disk, git. They can
//! go away under it. Here it is found out which, by looking: nothing is written to try, and
//! nobody is waited for.

use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::fs::{Access, access, statvfs};
use theseus_host::ledger::{Ledger, Refusal, try_write};
use theseus_tui::Trouble;

/// With less room than this a message may not fit.
const ROOM: u64 = 256 * 1024;
/// A git at work has its lock for less time than this.
const AT_WORK: Duration = Duration::from_secs(3);

/// The ground as it was when it was last looked at.
pub struct Ground {
    db: PathBuf,
    world: PathBuf,
    /// The folder the bridge works in; `None`: it was gone from the start.
    home: Option<PathBuf>,
    /// The ledger's file, once there was one.
    file: Option<(u64, u64)>,
    /// That file, open: it can be read after it is deleted, to know a copy of it again.
    read: Option<Ledger>,
    git: Option<PathBuf>,
    trouble: Option<Trouble>,
}

/// What changed since the last look, besides the trouble.
#[derive(Default)]
pub struct Seen {
    pub news: Vec<String>,
    /// The trouble is over: what waited for that can go on.
    pub back: bool,
}

impl Ground {
    pub fn under(db: &Path, world: &Path) -> Ground {
        let home = std::env::current_dir().ok();
        Ground {
            db: db.to_path_buf(),
            world: world.to_path_buf(),
            home,
            file: identity(db),
            read: Ledger::open_existing(db).ok().flatten(),
            git: theseus_host::canon::git_dir(world),
            trouble: None,
        }
    }

    pub fn trouble(&self) -> Option<&Trouble> {
        self.trouble.as_ref()
    }

    /// Looks again. `doubt`: something was refused, so whether the ledger can be written is looked
    /// at too, as it is while it could not. `waits`: something waits for git to be free.
    pub fn look(&mut self, doubt: bool, waits: impl FnOnce() -> bool) -> Seen {
        let mut seen = Seen::default();
        let doubt = doubt || self.trouble.as_ref().is_some_and(Trouble::keeps_nothing);
        let now = self
            .places(&mut seen.news)
            .or_else(|| doubt.then(|| self.refuses()).flatten())
            .or_else(|| self.git(waits));
        seen.back = self.trouble.is_some() && now.is_none();
        self.trouble = now;
        seen
    }

    /// `p` in full, for whoever has to find it.
    fn full(&self, p: &Path) -> PathBuf {
        match &self.home {
            // without the dot or slash at the end of `./`
            Some(home) => home.join(p).components().collect(),
            None => p.to_path_buf(),
        }
    }

    /// Whether the folder and the ledger are where they were.
    fn places(&mut self, news: &mut Vec<String>) -> Option<Trouble> {
        if let Some(home) = &mut self.home {
            match std::env::current_dir() {
                Ok(now) if now == *home => {}
                Ok(now) => {
                    let to = now.display();
                    news.push(format!("This project's folder is {to} now. I go on there."));
                    *home = now;
                }
                // deleted, and there again: another folder by the same name
                Err(_) if std::env::set_current_dir(&*home).is_ok() => {}
                Err(_) => return Some(Trouble::Folder(home.clone())),
            }
        }
        match (self.file, identity(&self.db)) {
            (Some(_), None) => {
                let folder = self.db.parent().filter(|d| !d.exists());
                return Some(Trouble::Records(self.full(folder.unwrap_or(&self.db))));
            }
            (Some(was), Some(now)) if was != now => {
                let new = Ledger::open_existing(&self.db).ok().flatten();
                let empty = |l: &Ledger| l.conversation().is_ok_and(|c| c.is_none());
                let known = self.read.as_ref().zip(new.as_ref());
                let file = self.full(&self.db);
                if new.as_ref().is_none_or(empty) {
                    news.push(format!(
                        "My records of this project were taken away. I begin with empty ones: {}",
                        file.display()
                    ));
                } else if !known.is_some_and(|(old, new)| goes_on(old, new)) {
                    news.push(format!(
                        "Other records lie at {} now. I go on with those.",
                        file.display()
                    ));
                }
                self.file = Some(now);
                self.read = new;
            }
            (None, Some(now)) => {
                self.file = Some(now);
                self.read = Ledger::open_existing(&self.db).ok().flatten();
            }
            _ => {}
        }
        None
    }

    /// Why the ledger takes no word now.
    fn refuses(&self) -> Option<Trouble> {
        if self.file.is_none() {
            // it would be made in the first folder there is on the way to it
            let there = self.db.ancestors().skip(1);
            let there = there
                .map(|d| {
                    if d.as_os_str().is_empty() {
                        Path::new(".")
                    } else {
                        d
                    }
                })
                .find(|d| d.exists())?;
            let folder = || self.full(there.strip_prefix(".").unwrap_or(there));
            return match access(there, Access::WRITE_OK) {
                Err(_) => Some(Trouble::ReadOnly(folder())),
                Ok(()) => full(there).then(|| Trouble::Full(folder())),
            };
        }
        let folder = || self.full(self.db.parent().unwrap_or(&self.db));
        match try_write(&self.db).err().and_then(|e| e.refusal()) {
            Some(Refusal::Held) => match holder(&self.db) {
                Some(Holder::Us) => None,
                Some(Holder::Other(by)) => Some(Some(by)),
                None => Some(None),
            }
            .map(|by| Trouble::Held {
                file: self.full(&self.db),
                by,
            }),
            Some(Refusal::Full) => Some(Trouble::Full(folder())),
            Some(Refusal::ReadOnly | Refusal::Gone) => Some(Trouble::ReadOnly(folder())),
            None => full(&self.db).then(|| Trouble::Full(folder())),
        }
    }

    fn git(&mut self, waits: impl FnOnce() -> bool) -> Option<Trouble> {
        match theseus_host::canon::git_dir(&self.world) {
            Some(now) => self.git = Some(now),
            None => {
                let was = self.git.as_ref()?;
                return (!was.exists()).then(|| Trouble::GitGone(was.clone()));
            }
        }
        let lock = self.git.as_ref()?.join("index.lock");
        let since = lock.metadata().and_then(|m| m.modified()).ok()?;
        let old = since.elapsed().is_ok_and(|t| t >= AT_WORK);
        (old && waits()).then_some(Trouble::GitHeld(lock))
    }
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    path.metadata().ok().map(|m: Metadata| (m.dev(), m.ino()))
}

/// Whether `new` has all of the talk that `old` has.
fn goes_on(old: &Ledger, new: &Ledger) -> bool {
    let last = |l: &Ledger| {
        let talk = l.conversation()?.map(|c| l.talk(c)).transpose()?;
        Ok::<_, theseus_host::ledger::Error>(talk.and_then(|t| t.last().cloned()))
    };
    match last(old) {
        Ok(Some(line)) => new.message(line.id).is_ok_and(|same| same == line),
        Ok(None) => true,
        Err(_) => false,
    }
}

fn full(at: &Path) -> bool {
    statvfs(at).is_ok_and(|s| s.f_bavail.saturating_mul(s.f_frsize) < ROOM)
}

enum Holder {
    /// A crew of this very process, for a moment.
    Us,
    Other(String),
}

/// Who has the write lock of the ledger at `db`, where the system tells.
fn holder(db: &Path) -> Option<Holder> {
    let beside = |end: &str| {
        let mut name = db.as_os_str().to_owned();
        name.push(end);
        PathBuf::from(name)
    };
    let files = [beside("-shm"), db.to_path_buf()];
    let nodes = files.map(|f| f.metadata().map(|m| m.ino()).ok());
    let locks = std::fs::read_to_string("/proc/locks").ok()?;
    // `1: POSIX  ADVISORY  WRITE 1234 08:01:5678 120 120`; one that waits has `->` after the number
    let pid: u32 = locks.lines().find_map(|line| {
        let mut it = line.split_whitespace().skip(1);
        let (kind, _, how) = (it.next()?, it.next()?, it.next()?);
        let (pid, file) = (it.next()?, it.next()?);
        let node = file.rsplit(':').next()?.parse().ok()?;
        let ours = kind == "POSIX" && how == "WRITE" && nodes.contains(&Some(node));
        ours.then(|| pid.parse().ok())?
    })?;
    if pid == std::process::id() {
        return Some(Holder::Us);
    }
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(Holder::Other(match name.trim() {
        "theseus" => format!("Another Theseus (process {pid})"),
        name => format!("The program “{name}” (process {pid})"),
    }))
}

#[cfg(test)]
mod tests {
    use std::fs::{Permissions, create_dir_all, remove_dir_all, rename, set_permissions, write};
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    struct Ship {
        dir: tempfile::TempDir,
        ground: Ground,
    }

    fn ship() -> Ship {
        let dir = tempfile::tempdir().unwrap();
        let (world, git) = (dir.path().join("p/world"), dir.path().join("p/.git"));
        create_dir_all(&world).unwrap();
        create_dir_all(&git).unwrap();
        create_dir_all(dir.path().join("p/.theseus")).unwrap();
        let db = dir.path().join("p/.theseus/ledger.sqlite");
        let l = Ledger::open(&db).unwrap();
        l.open_conversation("Talk", "world").unwrap();
        drop(l);
        let ground = Ground::under(&db, &world);
        Ship { dir, ground }
    }

    impl Ship {
        fn at(&self, p: &str) -> PathBuf {
            self.dir.path().join(p)
        }
        fn look(&mut self, doubt: bool) -> (Option<Trouble>, Seen) {
            let seen = self.ground.look(doubt, || true);
            (self.ground.trouble().cloned(), seen)
        }
    }

    #[test]
    fn records_that_go_away_are_missed_and_known_again() {
        let mut s = ship();
        assert_eq!(s.look(true).0, None);
        rename(s.at("p/.theseus"), s.at("kept")).unwrap();
        assert!(matches!(s.look(false).0, Some(Trouble::Records(_))));
        // a copy is another file with the same in it
        create_dir_all(s.at("p/.theseus")).unwrap();
        std::fs::copy(s.at("kept/ledger.sqlite"), s.at("p/.theseus/ledger.sqlite")).unwrap();
        let (trouble, seen) = s.look(false);
        assert_eq!((trouble, seen.back, seen.news), (None, true, vec![]));

        remove_dir_all(s.at("p/.theseus")).unwrap();
        s.look(false);
        create_dir_all(s.at("p/.theseus")).unwrap();
        drop(Ledger::open(&s.at("p/.theseus/ledger.sqlite")).unwrap());
        let (_, seen) = s.look(false);
        assert!(
            seen.news[0].contains("I begin with empty ones"),
            "{:?}",
            seen.news
        );
    }

    #[test]
    fn a_ledger_that_may_not_be_written_or_is_held_is_told_apart() {
        let mut s = ship();
        let db = s.at("p/.theseus/ledger.sqlite");
        let other = rusqlite::Connection::open(&db).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        // this very process is no other program
        assert_eq!(s.look(true).0, None);
        other.execute_batch("ROLLBACK").unwrap();
        drop(other);

        // SQLite goes on with a file it has open, whatever becomes of its mode
        s.ground.read = None;
        set_permissions(&db, Permissions::from_mode(0o444)).unwrap();
        if std::fs::OpenOptions::new().write(true).open(&db).is_ok() {
            return; // root may write anything
        }
        assert_eq!(s.look(false).0, None, "nothing was refused yet");
        assert!(matches!(s.look(true).0, Some(Trouble::ReadOnly(_))));
        // it is looked at until it is mended
        assert!(matches!(s.look(false).0, Some(Trouble::ReadOnly(_))));
        set_permissions(&db, Permissions::from_mode(0o644)).unwrap();
        let (trouble, seen) = s.look(false);
        assert_eq!((trouble, seen.back), (None, true));
    }

    #[test]
    fn git_gone_is_told_and_a_lock_only_when_it_is_old_and_in_the_way() {
        let mut s = ship();
        rename(s.at("p/.git"), s.at("g")).unwrap();
        assert!(matches!(s.look(false).0, Some(Trouble::GitGone(_))));
        rename(s.at("g"), s.at("p/.git")).unwrap();
        assert!(s.look(false).1.back);

        let lock = s.at("p/.git/index.lock");
        write(&lock, "").unwrap();
        assert_eq!(s.look(false).0, None, "a git at work");
        let old = std::time::SystemTime::now() - AT_WORK * 2;
        let file = std::fs::File::options().write(true).open(&lock).unwrap();
        file.set_modified(old).unwrap();
        s.ground.look(false, || false);
        assert_eq!(s.ground.trouble(), None, "nothing waits for it");
        assert!(matches!(s.look(false).0, Some(Trouble::GitHeld(_))));
        std::fs::remove_file(&lock).unwrap();
        assert!(s.look(false).1.back);
    }
}
