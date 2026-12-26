//! What `bwrap` lays over what: the whole file system as it is, and over it the covers of what is
//! kept, the outer ones first.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::fs::FileTypeExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::Access;

use crate::kept::{Keep, open_to_us};
use crate::place;
use crate::trial::Tools;

/// What lies over a path. A later one is stronger, where two are meant for the same path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Cover {
    /// Itself. What is mounted cannot be renamed, so nobody can put another folder in its place.
    Held,
    /// Itself again, inside of what is hidden.
    Open,
    /// Itself, and nothing in it changes.
    Fixed,
    /// Nothing. A command that connects to a socket there finds none.
    Gone,
    /// An empty folder.
    Empty,
    /// An empty folder with these files in it, which do not change.
    Settings(Vec<(&'static str, PathBuf)>),
}

/// For whom the covers are.
#[derive(Clone, Copy)]
pub(crate) enum For<'a> {
    /// The process that keeps a run's space open. Its view can be reached from the run's commands,
    /// through `/proc`, and so nothing may change in it at all.
    Keeper,
    /// A command of a run. The run's commands share what they put into the emptied folders.
    Command(&'a Path),
    /// A command by itself.
    Alone,
}

/// The arguments for `bwrap` up to the program. `work`: the folders the command has work in.
pub(crate) fn args(
    tools: &Tools,
    kept: &[Keep],
    work: &[PathBuf],
    whom: For<'_>,
) -> std::io::Result<Vec<OsString>> {
    let mut out = Args(Vec::new());
    match whom {
        For::Keeper => out.add(["--ro-bind", "/", "/"]),
        _ => out.add(["--dev-bind", "/", "/"]),
    }
    devices(&mut out);
    out.add(["--proc", "/proc"]);
    let mut settings = Vec::new();
    for (path, cover) in covers(kept, work) {
        match cover {
            // nothing changes there anyway
            Cover::Held | Cover::Open | Cover::Fixed if matches!(whom, For::Keeper) => {}
            Cover::Held | Cover::Open => out.over("--dev-bind", &path, &path),
            Cover::Fixed => out.over("--ro-bind", &path, &path),
            Cover::Gone => out.over("--ro-bind-try", Path::new("/dev/null"), &path),
            Cover::Empty => match whom {
                For::Command(folders) => {
                    let folder = folders.join(flat(&path));
                    private(&folder)?;
                    out.over("--bind", &folder, &path);
                }
                _ => out.on("--tmpfs", &path),
            },
            Cover::Settings(shown) => {
                out.on("--tmpfs", &path);
                for (name, file) in shown {
                    out.over("--ro-bind-try", &file, &path.join(name));
                }
                settings.push(path);
            }
        }
    }
    for (copy, file) in &tools.ssh {
        out.over("--ro-bind-try", copy, file);
    }
    for dir in settings {
        out.on("--remount-ro", &dir);
    }
    Ok(out.0)
}

struct Args(Vec<OsString>);

impl Args {
    fn add<const N: usize>(&mut self, args: [&str; N]) {
        self.0.extend(args.map(OsString::from));
    }

    fn on(&mut self, what: &str, path: &Path) {
        self.0.extend([what.into(), path.into()]);
    }

    fn over(&mut self, what: &str, from: &Path, to: &Path) {
        self.0.extend([what.into(), from.into(), to.into()]);
    }
}

/// A name for the folder that stands in for `path`: the same for every command of a run.
fn flat(path: &Path) -> String {
    let name = path.to_string_lossy();
    name.chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .take(80)
        .collect()
}

fn private(folder: &Path) -> std::io::Result<()> {
    let mut maker = std::fs::DirBuilder::new();
    std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
    match maker.create(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    }
}

/// The devices as they are, but for the terminals and what can type for the user. The bridge asks
/// for its picks on a terminal: a command that could write to it could show another question, and
/// one that types could answer.
fn devices(out: &mut Args) {
    out.add(["--dev", "/dev"]);
    let made = [
        "null", "zero", "full", "random", "urandom", "tty", "pts", "ptmx", "stdin", "stdout",
        "stderr", "fd", "core", "console",
    ];
    let types = ["uinput", "uhid", "vhci", "input"];
    let entries = std::fs::read_dir("/dev").into_iter().flatten().flatten();
    let mut entries: Vec<_> = entries.collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let after = |head: &str| name.strip_prefix(head);
        // tty0, tty1, …, and what shows them
        let screen = after("tty").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
            || after("vcs").is_some();
        if screen || made.contains(&&*name) || types.contains(&&*name) {
            continue;
        }
        let (path, Ok(kind)) = (entry.path(), entry.file_type()) else {
            continue;
        };
        if kind.is_symlink() {
            if let Ok(to) = std::fs::read_link(&path) {
                out.over("--symlink", &to, &path);
            }
        } else if kind.is_dir()
            || [Access::READ_OK, Access::WRITE_OK]
                .into_iter()
                .any(|a| rustix::fs::access(&path, a).is_ok())
        {
            out.over("--dev-bind-try", &path, &path);
        }
    }
}

fn covers(kept: &[Keep], work: &[PathBuf]) -> Vec<(PathBuf, Cover)> {
    let mut all: BTreeMap<PathBuf, Cover> = BTreeMap::new();
    let mut put = |path: PathBuf, cover: Cover| {
        let there = all.entry(path).or_insert_with(|| cover.clone());
        if *there < cover {
            *there = cover;
        }
    };
    for keep in kept {
        let path = keep.path().to_path_buf();
        // Theseus could not make it, and with the same rights nor can a command
        if matches!(keep, Keep::File(_)) && !path.exists() {
            continue;
        }
        for dir in path.ancestors().skip(1) {
            if dir.parent().is_some_and(open_to_us) {
                put(dir.to_path_buf(), Cover::Held);
            }
        }
        let cover = match keep {
            Keep::Folder(_) | Keep::File(_) => Cover::Fixed,
            Keep::Settings(_, shown) => Cover::Settings(shown.clone()),
            Keep::Secret(_) => Cover::Gone,
        };
        put(path, cover);
    }
    let work: Vec<PathBuf> = (work.iter())
        .filter_map(|d| d.canonicalize().ok())
        .collect();
    let session = Session::now();
    let hidden = session.folders(&work);
    for dir in &hidden {
        put(dir.clone(), Cover::Empty);
    }
    let within = |path: &Path| hidden.iter().any(|h| path != h && path.starts_with(h));
    for socket in session.sockets {
        if !within(&socket) {
            put(socket, Cover::Gone);
        }
    }
    let scratch = std::env::temp_dir().canonicalize().ok();
    for path in work.into_iter().chain(scratch).chain(session.kept_open) {
        if within(&path) {
            put(path, Cover::Open);
        }
    }
    standing(all)
}

/// Leaves out what lies under a stronger cover already.
fn standing(all: BTreeMap<PathBuf, Cover>) -> Vec<(PathBuf, Cover)> {
    let mut out: Vec<(PathBuf, Cover)> = Vec::new();
    // a folder comes before what is in it
    for (path, cover) in all {
        let over = out.iter().rfind(|(p, _)| path.starts_with(p));
        let stands = match over.map(|(_, c)| c) {
            None | Some(Cover::Held | Cover::Open) => true,
            Some(Cover::Fixed) => !matches!(cover, Cover::Held | Cover::Open | Cover::Fixed),
            Some(Cover::Gone | Cover::Settings(_)) => false,
            Some(Cover::Empty) => cover == Cover::Open,
        };
        if stands {
            out.push((path, cover));
        }
    }
    out
}

/// What takes orders for the user's session, and would carry them out outside of the shield: the
/// service manager, terminals, editors, the desktop.
struct Session {
    folders: Vec<PathBuf>,
    sockets: Vec<PathBuf>,
    /// What stays open in the emptied folders: the agent that signs in with ssh.
    kept_open: Vec<PathBuf>,
}

impl Session {
    fn now() -> Session {
        let us = rustix::process::geteuid().as_raw();
        let user = std::env::var("USER").unwrap_or_default();
        let mut folders: Vec<PathBuf> = vec![
            place::all(),
            format!("/run/user/{us}").into(),
            format!("/tmp/tmux-{us}").into(),
            format!("/tmp/zellij-{us}").into(),
        ];
        folders.extend(std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from));
        for dir in ["TMUX_TMPDIR", "SCREENDIR"] {
            let dir = std::env::var_os(dir).map(PathBuf::from);
            folders.extend(dir.map(|d| match d.join(format!("tmux-{us}")) {
                tmux if tmux.is_dir() => tmux,
                _ => d,
            }));
        }
        if !user.is_empty() {
            let screens = ["/run/screen", "/run/screens", "/tmp/screens"];
            folders.extend(screens.map(|d| Path::new(d).join(format!("S-{user}"))));
        }
        let real = |p: PathBuf| p.is_absolute().then(|| p.canonicalize().ok()).flatten();
        let mut session = Session {
            folders: folders.into_iter().filter_map(real).collect(),
            sockets: Vec::new(),
            kept_open: Vec::new(),
        };
        // Whatever socket the environment names is of this session. Docker is a tool of the work.
        for (name, value) in std::env::vars_os() {
            let Some(socket) = value.to_str().and_then(socket) else {
                continue;
            };
            match name.to_str() {
                Some("SSH_AUTH_SOCK") => session.kept_open.push(socket),
                Some("DOCKER_HOST" | "CONTAINER_HOST") => {}
                _ => session.sockets.push(socket),
            }
        }
        session
    }

    /// Those that can be hidden without hiding everybody's: some systems have the runtime folder
    /// in `/tmp`, or name one that holds more.
    fn folders(&self, work: &[PathBuf]) -> Vec<PathBuf> {
        let home = std::env::home_dir().and_then(|d| d.canonicalize().ok());
        let shared = ["/tmp", "/var/tmp", "/dev/shm"].map(PathBuf::from);
        let needed: Vec<&PathBuf> = home.iter().chain(&shared).collect();
        (self.folders.iter())
            .filter(|dir| dir.is_dir() && !work.contains(dir))
            .filter(|dir| !needed.iter().any(|n| n.starts_with(dir)))
            .cloned()
            .collect()
    }
}

/// The socket that a value of the environment names: a path, or an address such as
/// `unix:path=/run/user/1000/bus` or `/tmp/tmux-1000/default,1234,0`.
fn socket(value: &str) -> Option<PathBuf> {
    let at = value.split([';', ',']).find_map(|part| {
        let part = part.strip_prefix("unix:").unwrap_or(part);
        let part = part.strip_prefix("path=").unwrap_or(part);
        let part = part.strip_prefix("//").map_or(part, |_| &part[2..]);
        part.starts_with('/').then_some(part)
    })?;
    let path = Path::new(at);
    // `..` in there would name something else once links are followed
    if path.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let is = std::fs::metadata(path).is_ok_and(|m| m.file_type().is_socket());
    is.then(|| path.canonicalize().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_lies_under_a_stronger_cover_is_left_out() {
        let at = |list: &[(&str, Cover)]| -> Vec<(String, Cover)> {
            let all = list.iter().map(|(p, c)| (PathBuf::from(p), c.clone()));
            let left = standing(all.collect());
            { left }
                .into_iter()
                .map(|(p, c)| (p.display().to_string(), c))
                .collect()
        };
        use Cover::{Empty, Fixed, Gone, Held, Open, Settings};
        let shown = vec![("config.toml", PathBuf::from("/a/c/config.toml"))];
        let all = [
            ("/a", Held),
            ("/a/c", Settings(shown)),
            ("/a/c/x", Gone),
            ("/a/p", Held),
            ("/a/p/.t", Fixed),
            ("/a/p/.t/f", Fixed),
            ("/a/p/.t/s", Gone),
            ("/run", Empty),
            ("/run/agent", Open),
            ("/run/p", Open),
            ("/run/p/.t", Fixed),
            ("/run/q", Held),
        ];
        let left: Vec<String> = at(&all).into_iter().map(|(p, _)| p).collect();
        assert_eq!(
            left,
            [
                "/a",
                "/a/c",
                "/a/p",
                "/a/p/.t",
                "/a/p/.t/s",
                "/run",
                "/run/agent",
                "/run/p",
                "/run/p/.t",
            ]
        );
    }

    #[test]
    fn the_sockets_that_the_environment_names_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let at = dir.join("s");
        let _listens = std::os::unix::net::UnixListener::bind(&at).unwrap();
        let name = at.display();
        for value in [
            format!("{name}"),
            format!("{name},1234,0"),
            format!("unix:{name}"),
            format!("unix://{name}"),
            format!("unix:path={name},guid=0"),
        ] {
            assert_eq!(socket(&value).as_ref(), Some(&at), "{value}");
        }
        for value in ["", "unix:@kitty", "tcp:host=localhost", "/etc/passwd", "x"] {
            assert_eq!(socket(value), None, "{value}");
        }
    }
}
