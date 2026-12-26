//! What is Theseus's own, named in one place: the commands of a crew and the file calls that run
//! inside Theseus are both held to this list.

use std::ffi::OsStr;
use std::fmt;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use theseus_ledger::files;

/// The files of the settings folder that anyone may read. Whatever else is in there is kept secret:
/// the sign-ins, and the names under which they are written anew.
const SHOWN: [&str; 2] = ["config.toml", "models.toml"];

/// The files SQLite and Theseus keep beside a ledger. A journal that is not there yet matters too:
/// SQLite plays one back into the ledger when it next opens it.
const BESIDE: [&str; 5] = ["-wal", "-shm", "-journal", ".talk", ".keeper"];

/// One thing on the list, by its real path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Keep {
    /// A folder: it can be read, and nothing in it changes.
    Folder(PathBuf),
    /// A file in a folder where crews have work: it can be read, and does not change.
    File(PathBuf),
    /// The settings folder: nothing in it changes, and only these of its files can be read, each
    /// with the file it leads to.
    Settings(PathBuf, Vec<(&'static str, PathBuf)>),
    /// A file that cannot even be read.
    Secret(PathBuf),
}

impl Keep {
    pub(crate) fn path(&self) -> &Path {
        match self {
            Keep::Folder(p) | Keep::File(p) | Keep::Settings(p, _) | Keep::Secret(p) => p,
        }
    }
}

/// Where Theseus's own things are, as they were named.
#[derive(Default)]
pub(crate) struct Known {
    ledgers: Vec<PathBuf>,
    folders: Vec<PathBuf>,
    settings: Vec<PathBuf>,
    program: Option<PathBuf>,
}

fn var(name: &str) -> Option<PathBuf> {
    let set = std::env::var_os(name).filter(|v| !v.is_empty());
    set.map(PathBuf::from)
}

impl Known {
    /// The settings of the user this process runs for, wherever the next one may look for them, and
    /// the program that is running.
    pub(crate) fn here() -> Known {
        let folders = [
            var("XDG_CONFIG_HOME"),
            var("HOME").map(|h| h.join(".config")),
        ];
        let mut settings: Vec<PathBuf> = folders.into_iter().flatten().collect();
        settings.retain(|dir| dir.is_absolute());
        settings.iter_mut().for_each(|dir| dir.push("theseus"));
        settings.dedup();
        Known::with(settings)
    }

    /// Settings in these folders, and the program that is running.
    pub(crate) fn with(settings: Vec<PathBuf>) -> Known {
        Known {
            settings,
            program: std::env::current_exe().ok(),
            ..Known::default()
        }
    }

    pub(crate) fn ledger(&mut self, db: &Path) {
        add(&mut self.ledgers, db);
    }

    pub(crate) fn folder(&mut self, dir: &Path) {
        add(&mut self.folders, dir);
    }

    /// The whole list, by real paths. What belongs on it and is not there yet is made, empty: a
    /// file that is not there can be neither covered nor kept from being made.
    pub(crate) fn list(&self) -> Vec<Keep> {
        let mut out = Vec::new();
        for db in &self.ledgers {
            ledger(db, &mut out);
        }
        for dir in &self.folders {
            out.extend(dir.canonicalize().ok().map(Keep::Folder));
        }
        for dir in &self.settings {
            settings(dir, &mut out);
        }
        // a build of Theseus that runs from the project it is built in must be able to replace it
        let program = self.program.as_ref().and_then(|p| p.canonicalize().ok());
        let project = std::env::current_dir().and_then(|d| d.canonicalize());
        let built = |p: &PathBuf| project.as_ref().is_ok_and(|d| p.starts_with(d));
        out.extend(program.filter(|p| !built(p)).map(Keep::File));
        let mut once: Vec<Keep> = Vec::new();
        for keep in out {
            if !once.contains(&keep) {
                once.push(keep);
            }
        }
        once
    }

    pub(crate) fn gaps(&self) -> Vec<String> {
        let mut out = Vec::new();
        let ways = (self.ledgers.iter())
            .chain(&self.folders)
            .chain(&self.settings)
            .chain(&self.program);
        for way in ways {
            for link in links(way) {
                let said = format!(
                    "{} is a link that a command can point elsewhere.",
                    link.display()
                );
                if !out.contains(&said) {
                    out.push(said);
                }
            }
        }
        #[cfg(unix)]
        for file in (self.ledgers.iter().cloned())
            .chain(self.settings.iter().map(|dir| dir.join("auth.json")))
        {
            use std::os::unix::fs::MetadataExt;
            if std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.nlink() > 1) {
                out.push(format!(
                    "{} has a second name somewhere, and that one is open.",
                    file.display()
                ));
            }
        }
        out
    }
}

fn add(to: &mut Vec<PathBuf>, path: &Path) {
    let whole = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    if !to.contains(&whole) {
        to.push(whole);
    }
}

/// The links on the way to `path` that somebody with the user's rights can replace.
fn links(path: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for at in path.ancestors() {
        let link = std::fs::symlink_metadata(at).is_ok_and(|m| m.is_symlink());
        if link && at.parent().is_some_and(open_to_us) {
            out.push(at.to_path_buf());
        }
    }
    out
}

/// Whether this user may change what is in the folder, or may let themselves.
#[cfg(unix)]
pub(crate) fn open_to_us(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let us = rustix::process::geteuid();
    us.is_root()
        || std::fs::metadata(dir).is_ok_and(|m| m.uid() == us.as_raw())
        || rustix::fs::access(dir, rustix::fs::Access::WRITE_OK).is_ok()
}

#[cfg(not(unix))]
pub(crate) fn open_to_us(_: &Path) -> bool {
    true
}

/// `path` with every link before its last name followed.
fn real_parent(path: &Path) -> Option<PathBuf> {
    let dir = path.parent()?.canonicalize().ok()?;
    Some(dir.join(path.file_name()?))
}

fn with(path: &Path, end: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(end);
    path.with_file_name(name)
}

/// There from now on, if it can be: whoever may not make it is no more able to from a command.
///
/// It is made without being opened. These are files that SQLite locks, and to close one takes
/// away every lock that this process has on it, whichever connection holds it: another process
/// would write into the middle of a transaction, and the ledger would be broken for good.
#[cfg(target_os = "linux")]
fn make(file: &Path) {
    use rustix::fs::{CWD, FileType, Mode, mknodat};
    let _ = mknodat(CWD, file, FileType::RegularFile, Mode::from(0o644), 0);
}

/// Only what is mounted over it needs it to be there.
#[cfg(not(target_os = "linux"))]
fn make(_: &Path) {}

fn ledger(db: &Path, out: &mut Vec<Keep>) {
    let Some(named) = real_parent(db) else {
        return;
    };
    let own = |file: &Path| {
        let dir = file.parent().unwrap_or(Path::new("/"));
        (dir.file_name() == Some(OsStr::new(".theseus"))).then(|| Keep::Folder(dir.to_path_buf()))
    };
    out.extend(own(&named));
    // the ledger itself may be a link
    let real = named.canonicalize().unwrap_or(named);
    if let Some(folder) = own(&real) {
        out.push(folder);
        return;
    }
    let crews = with(&real, ".crews");
    let _ = std::fs::create_dir_all(&crews);
    out.extend(crews.canonicalize().ok().map(Keep::Folder));
    let beside = BESIDE.map(|end| with(&real, end));
    let pen = real.with_extension("genesis.lock");
    for file in std::iter::once(real.clone()).chain(beside).chain([pen]) {
        make(&file);
        out.push(Keep::File(file.canonicalize().unwrap_or(file)));
    }
    // One that is not there is not made: this may be the folder of a project that has nothing to
    // do with the name.
    let config = real.with_file_name("config.toml");
    out.extend(config.canonicalize().ok().map(Keep::File));
}

fn settings(dir: &Path, out: &mut Vec<Keep>) {
    let mut maker = std::fs::DirBuilder::new();
    maker.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
    let _ = maker.create(dir);
    let Ok(real) = dir.canonicalize() else {
        return;
    };
    let mut shown = Vec::new();
    for entry in std::fs::read_dir(&real).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Ok(to) = entry.path().canonicalize() else {
            continue;
        };
        let known = SHOWN.into_iter().find(|s| name == *s);
        // where they are links, what they lead to is Theseus's own as well
        let away = !to.starts_with(&real);
        match known {
            Some(name) => {
                if away {
                    out.push(Keep::File(to.clone()));
                }
                shown.push((name, to));
            }
            None if away && to.is_file() => out.push(Keep::Secret(to)),
            None => {}
        }
    }
    shown.sort();
    out.push(Keep::Settings(real, shown));
}

/// A file call that the shield refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shielded(String);

impl fmt::Display for Shielded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Shielded {}

fn refused(path: &Path, what: &str) -> Shielded {
    Shielded(format!(
        "{} is Theseus's own, and the shield keeps it from being {what}",
        path.display()
    ))
}

/// The way to a file that a call may write. While it is held, the folder it leads through is the
/// one that was looked at, whatever a command makes of the links meanwhile.
pub struct Way {
    path: PathBuf,
    _dir: Option<File>,
}

impl Way {
    /// The path to write to, and to put a file beside.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn plain(path: &Path) -> Way {
        Way {
            path: path.to_path_buf(),
            _dir: None,
        }
    }

    pub(crate) fn to(path: &Path, kept: &[Keep]) -> Result<Way, Shielded> {
        let (Some(name), Some(dir)) = (path.file_name(), path.parent()) else {
            return Ok(Way::plain(path));
        };
        let here = match dir.as_os_str().is_empty() {
            true => Path::new("."),
            false => dir,
        };
        // a folder that is not there is for the call to stumble over
        let Ok(open) = files::open(here) else {
            return Ok(Way::plain(path));
        };
        let (way, held) = match held(&open) {
            Some(held) => (held.join(name), Some(open)),
            None => (path.to_path_buf(), None),
        };
        let kept = Kept::of(kept);
        let real = real_parent(&way).unwrap_or_else(|| path.to_path_buf());
        // what a link there leads to counts too: what it held goes on record
        let leads = way.canonicalize().ok();
        if kept.holds(&real) || leads.is_some_and(|to| kept.holds(&to)) {
            return Err(refused(path, "changed by a crew"));
        }
        Ok(Way {
            path: way,
            _dir: held,
        })
    }
}

/// A path that goes on leading to `file` itself, if this system has one.
#[cfg(target_os = "linux")]
fn held(file: &File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;
    let path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    path.exists().then_some(path)
}

#[cfg(not(target_os = "linux"))]
fn held(_: &File) -> Option<PathBuf> {
    None
}

/// `Err`: the open `file`, which a script named as `path`, is a secret.
pub(crate) fn readable(path: &Path, file: &File, kept: &[Keep]) -> Result<(), Shielded> {
    let real = held(file).unwrap_or_else(|| path.to_path_buf());
    let real = real
        .canonicalize()
        .unwrap_or_else(|_| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()));
    let this = file.metadata().ok().and_then(|m| id(&m));
    for keep in kept {
        let secret = match keep {
            Keep::Secret(secret) => same(secret, this),
            Keep::Settings(dir, shown) => {
                let open = shown.iter().any(|(_, to)| same(to, this));
                // by another name of the file, too
                let of = std::fs::read_dir(dir).into_iter().flatten().flatten();
                !open && (inside(&real, dir) || { of }.any(|e| same(&e.path(), this)))
            }
            Keep::Folder(_) | Keep::File(_) => false,
        };
        if secret {
            return Err(refused(path, "read by a crew"));
        }
    }
    Ok(())
}

type Id = (u64, u64);

#[cfg(unix)]
fn id(meta: &std::fs::Metadata) -> Option<Id> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn id(_: &std::fs::Metadata) -> Option<Id> {
    None
}

fn id_of(path: &Path) -> io::Result<Option<Id>> {
    std::fs::metadata(path).map(|m| id(&m))
}

fn same(path: &Path, this: Option<Id>) -> bool {
    this.is_some() && id_of(path).is_ok_and(|it| it == this)
}

/// Whether the real path `path` lies in `dir`, by whatever name the file system takes for it.
fn inside(path: &Path, dir: &Path) -> bool {
    let this = id_of(dir).ok().flatten();
    path.ancestors().any(|at| at == dir || same(at, this))
}

/// The list as it is asked whether it holds a path: by name, and by what is there under any name.
struct Kept<'a> {
    list: &'a [Keep],
    ids: Vec<Id>,
}

impl Kept<'_> {
    fn of(list: &[Keep]) -> Kept<'_> {
        let mut ids: Vec<Id> = Vec::new();
        let mut know = |path: &Path| ids.extend(id_of(path).ok().flatten());
        for keep in list {
            know(keep.path());
            // a second name of a file in a folder that is kept: what is in it is still the ledger
            if let Keep::Folder(dir) | Keep::Settings(dir, _) = keep {
                let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
                files.for_each(|e| know(&e.path()));
            }
        }
        Kept { list, ids }
    }

    fn holds(&self, path: &Path) -> bool {
        path.ancestors().any(|at| {
            self.list.iter().any(|k| k.path() == at)
                || id_of(at)
                    .ok()
                    .flatten()
                    .is_some_and(|i| self.ids.contains(&i))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(home: &Path) -> Known {
        Known {
            settings: vec![home.join(".config/theseus")],
            ..Known::default()
        }
    }

    /// A home with settings and a sign-in, and a project with a ledger.
    fn ship() -> (tempfile::TempDir, PathBuf, Known) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join("p/.theseus")).unwrap();
        std::fs::create_dir_all(home.join(".config/theseus")).unwrap();
        for (file, text) in [
            ("p/.theseus/ledger.sqlite", "records"),
            ("p/a.txt", "work"),
            (".config/theseus/auth.json", "keys"),
            (".config/theseus/config.toml", "[crew]"),
        ] {
            std::fs::write(home.join(file), text).unwrap();
        }
        let mut known = known(&home);
        known.ledger(&home.join("p/.theseus/ledger.sqlite"));
        (dir, home, known)
    }

    #[test]
    fn a_file_call_finds_what_is_kept_by_any_name() {
        let (_dir, home, known) = ship();
        let at = |p: &str| home.join(p);
        std::fs::create_dir(at("p/sub")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(at("p/.theseus"), at("p/way")).unwrap();
            symlink(at("p/.theseus/ledger.sqlite"), at("p/one")).unwrap();
            symlink(at(".config"), at("p/conf")).unwrap();
            std::fs::hard_link(at("p/.theseus/ledger.sqlite"), at("p/twin")).unwrap();
            std::fs::hard_link(at(".config/theseus/auth.json"), at("p/keys")).unwrap();
        }
        let kept = known.list();
        for no in [
            "p/.theseus/ledger.sqlite",
            "p/.theseus/new",
            "p/sub/../.theseus/ledger.sqlite",
            "p/./.theseus/config.toml",
            "p/way/ledger.sqlite",
            "p/one",
            "p/twin",
            "p/keys",
            ".config/theseus/config.toml",
            ".config/theseus/auth.json",
            "p/conf/theseus/x",
        ] {
            let Err(why) = Way::to(&at(no), &kept) else {
                panic!("{no} may be written");
            };
            assert!(why.to_string().contains("Theseus's own"), "{why}");
        }
        for yes in ["p/a.txt", "p/new", "p/sub/.theseus", ".config/other"] {
            let way = Way::to(&at(yes), &kept).unwrap_or_else(|e| panic!("{yes}: {e}"));
            assert_eq!(real_parent(way.path()), real_parent(&at(yes)));
        }
        let read = |p: &str| readable(&at(p), &File::open(at(p)).unwrap(), &kept);
        for no in [
            ".config/theseus/auth.json",
            "p/keys",
            "p/conf/theseus/auth.json",
        ] {
            assert!(read(no).is_err(), "{no} may be read");
        }
        for yes in [
            "p/a.txt",
            "p/one",
            "p/.theseus/ledger.sqlite",
            ".config/theseus/config.toml",
        ] {
            assert_eq!(read(yes), Ok(()), "{yes}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_way_that_was_looked_at_stays_the_same_folder() {
        let (_dir, home, known) = ship();
        let at = |p: &str| home.join(p);
        std::fs::create_dir(at("p/sub")).unwrap();
        std::os::unix::fs::symlink(at("p/sub"), at("p/turn")).unwrap();
        let way = Way::to(&at("p/turn/ledger.sqlite"), &known.list()).unwrap();
        std::fs::remove_file(at("p/turn")).unwrap();
        std::os::unix::fs::symlink(at("p/.theseus"), at("p/turn")).unwrap();
        if cfg!(target_os = "linux") {
            std::fs::write(way.path(), "forged").unwrap();
            assert_eq!(
                std::fs::read_to_string(at("p/.theseus/ledger.sqlite")).unwrap(),
                "records"
            );
            assert!(at("p/sub/ledger.sqlite").exists());
        }
    }

    /// A ledger in a folder of its own is kept with the folder; one that `--db` puts among other
    /// files is kept file by file, and what is not there yet is made.
    #[test]
    fn a_ledger_is_kept_wherever_it_is() {
        let (_dir, home, mut known) = ship();
        let list = known.list();
        assert!(list.contains(&Keep::Folder(home.join("p/.theseus"))));
        assert!(!home.join("p/.theseus/ledger.sqlite-journal").exists());
        known.ledger(&home.join("p/my.db"));
        std::fs::write(home.join("p/my.db"), "").unwrap();
        let list = known.list();
        for name in [
            "my.db",
            "my.db-wal",
            "my.db-shm",
            "my.db-journal",
            "my.db.talk",
            "my.db.keeper",
            "my.genesis.lock",
        ] {
            let file = home.join("p").join(name);
            assert!(file.is_file() || cfg!(not(target_os = "linux")), "{name}");
            assert!(list.contains(&Keep::File(file)), "{name}");
        }
        assert!(list.contains(&Keep::Folder(home.join("p/my.db.crews"))));
        assert!(!home.join("p/config.toml").exists());
    }

    #[cfg(unix)]
    #[test]
    fn settings_that_are_links_are_kept_where_they_lead() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join("dots/keys")).unwrap();
        std::fs::create_dir_all(home.join(".config/theseus")).unwrap();
        std::fs::write(home.join("dots/config.toml"), "").unwrap();
        std::fs::write(home.join("dots/keys/auth.json"), "keys").unwrap();
        symlink(
            home.join("dots/config.toml"),
            home.join(".config/theseus/config.toml"),
        )
        .unwrap();
        symlink(
            home.join("dots/keys/auth.json"),
            home.join(".config/theseus/auth.json"),
        )
        .unwrap();
        let list = known(&home).list();
        assert!(list.contains(&Keep::File(home.join("dots/config.toml"))));
        assert!(list.contains(&Keep::Secret(home.join("dots/keys/auth.json"))));
        assert!(Way::to(&home.join("dots/config.toml"), &list).is_err());
        let keys = home.join("dots/keys/auth.json");
        assert!(readable(&keys, &File::open(&keys).unwrap(), &list).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn links_and_second_names_are_told() {
        let (_dir, home, mut known) = ship();
        assert_eq!(known.gaps(), Vec::<String>::new());
        std::os::unix::fs::symlink(home.join("p"), home.join("q")).unwrap();
        known.ledger(&home.join("q/.theseus/ledger.sqlite"));
        std::fs::hard_link(
            home.join("p/.theseus/ledger.sqlite"),
            home.join("p/.theseus/twin"),
        )
        .unwrap();
        let gaps = known.gaps().join("\n");
        assert!(gaps.contains("q is a link"), "{gaps}");
        assert!(gaps.contains("second name"), "{gaps}");
    }
}
