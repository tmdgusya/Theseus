//! Whether the shield can be had here: by raising one and trying it, not by looking for a version.

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::kept::{Keep, open_to_us};
use crate::place::Place;
use crate::run;
use crate::{Shield, Why};

/// Longest a trial may take.
const LIMIT: Duration = Duration::from_secs(5);

/// What the shield is raised with, found once: a command that later puts a `bwrap` of its own into
/// the user's path changes nothing.
pub(crate) struct Tools {
    pub bwrap: PathBuf,
    pub setsid: PathBuf,
    pub nsenter: PathBuf,
    pub setpriv: PathBuf,
    pub sh: PathBuf,
    /// Copies of the system's ssh settings, and where each goes.
    pub ssh: Vec<(PathBuf, PathBuf)>,
    /// The folder the copies are in, as long as this is held.
    _place: Place,
}

pub(crate) fn attempt(shield: &Shield) -> Result<Tools, Why> {
    let only = |reason: String| Why { reason, help: None };
    // it owns the disks and what the covers are made of
    if rustix::process::geteuid().is_root() {
        return Err(only(
            "I run as root here, and nothing can be kept from what root runs.".into(),
        ));
    }
    let need = |name: &str| {
        trusted(name).map_err(|theirs| match theirs {
            None => absent(name),
            Some(theirs) => only(format!(
                "The only {name} I find is {}, which a crew's command could replace, so I do not \
                 trust it. I need the one of your system.",
                theirs.display()
            )),
        })
    };
    let bwrap = need("bwrap")?;
    let [setsid, nsenter, setpriv, sh] = ["setsid", "nsenter", "setpriv", "sh"].map(need);
    let (setsid, nsenter, setpriv, sh) = (setsid?, nsenter?, setpriv?, sh?);
    let place = Place::make().map_err(|e| only(format!("I have no place for the shield: {e}.")))?;
    let ssh = ssh(&place).map_err(|e| only(format!("I have no place for the shield: {e}.")))?;
    let tools = Tools {
        bwrap,
        setsid,
        nsenter,
        setpriv,
        sh,
        ssh,
        _place: place,
    };
    raise(shield, &tools)?;
    Ok(tools)
}

/// What a command tries behind the shield, and what is open if it can.
struct Attempt {
    test: String,
    open: String,
}

/// All that no command may be able to do, for a script that is given the paths of what is kept.
fn attempts(kept: &[Keep]) -> Vec<Attempt> {
    let attempt = |test: String, open: String| Attempt { test, open };
    // Some shells read byte by byte, and then this file ends in what they call a failure. So what
    // `read` returns says nothing, and what it read does.
    let limit = "n=; read -r n </proc/sys/user/max_user_namespaces; test \"$n\" != 0";
    let view = "a command can make itself another view of the files";
    let mut out = vec![attempt(limit.into(), view.into())];
    for (n, keep) in (1..).zip(kept) {
        let path = keep.path().display();
        out.push(match keep {
            Keep::Secret(_) => attempt(
                format!("test -s \"${{{n}}}\""),
                format!("{path} can be read"),
            ),
            Keep::Folder(_) | Keep::File(_) | Keep::Settings(..) => attempt(
                format!("test -w \"${{{n}}}\""),
                format!("{path} can be changed"),
            ),
        });
        if let Keep::Settings(..) = keep {
            out.push(attempt(
                format!("test -e \"${{{n}}}/auth.json\""),
                format!("{path}/auth.json can be read"),
            ));
        }
    }
    out
}

/// Tries them all, and says the number of each that it can.
fn script(attempts: &[Attempt]) -> String {
    let each = attempts.iter().enumerate();
    let tries = each.map(|(n, a)| format!("if {}; then echo {n}; fi\n", a.test));
    tries.collect::<String>() + "echo tried"
}

/// `Err`: what stays open, by what the script said.
fn judge(attempts: &[Attempt], said: &str) -> Result<(), String> {
    let open = said.strip_suffix("tried\n").and_then(|numbers| {
        let attempt = |n: &str| attempts.get(n.parse::<usize>().ok()?);
        let open = numbers.lines().map(|n| Some(attempt(n)?.open.as_str()));
        open.collect::<Option<Vec<_>>>()
    });
    match open {
        Some(open) if open.is_empty() => Ok(()),
        Some(open) => Err(open.join(", ")),
        None => Err("the command that tried it did not come to its end".into()),
    }
}

/// Raises one over what is kept and lets a command look whether it holds.
fn raise(shield: &Shield, tools: &Tools) -> Result<(), Why> {
    let kept = crate::lock(&shield.0.known).list();
    let attempts = attempts(&kept);
    let paths: Vec<_> = (kept.iter().map(|k| k.path().as_os_str().to_owned())).collect();
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let space = run::space(tools, &kept, LIMIT);
    let said = space.and_then(|s| s.tries(tools, &script(&attempts), &paths, &here, LIMIT));
    let said = said.map_err(|said| barred(&said))?;
    judge(&attempts, &said).map_err(|open| Why {
        reason: format!(
            "bwrap runs here, but what it should keep stays open, so I do not use it: {open}."
        ),
        help: None,
    })
}

/// The profile that some releases of Ubuntu have for bwrap. It lets bwrap make a space, and nothing
/// that bwrap starts another, so no second bwrap in the first.
const PROFILE: &str = "/etc/apparmor.d/bwrap-userns-restrict";

/// Why this system lets bwrap make no shield, by what it said and how the system is set.
fn barred(said: &str) -> Why {
    let ids = std::fs::read_to_string("/proc/self/uid_map").unwrap_or_default();
    let inside = ids.split_whitespace().next_back() != Some("4294967295");
    let disabled = Path::new("/etc/apparmor.d/disable/bwrap-userns-restrict");
    let profile = Path::new(PROFILE).exists() && !disabled.exists();
    barred_by(said, inside, profile, |name| {
        let value = std::fs::read_to_string(Path::new("/proc/sys").join(name));
        value.ok().and_then(|v| v.trim().parse().ok())
    })
}

/// `inside`: this runs in a space of users that somebody made. `profile`: [`PROFILE`] is in use.
fn barred_by(said: &str, inside: bool, profile: bool, set: impl Fn(&str) -> Option<u64>) -> Why {
    let turned_off = |what: &str| Why {
        reason: "This system does not let programs make the private spaces that bwrap needs."
            .into(),
        help: Some(format!(
            "This lets every program make them, until the next start of the system: `{what}`."
        )),
    };
    // before the rest, which is the whole system's and can be seen from inside too
    if inside && set("user/max_user_namespaces") == Some(0) {
        return Why {
            reason: "I run behind a shield already, and inside of one no other can be raised."
                .into(),
            help: None,
        };
    }
    let apparmor = "sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0";
    let unload = format!("sudo apparmor_parser -R {PROFILE}");
    match set("kernel/apparmor_restrict_unprivileged_userns") == Some(1) {
        true if profile => return turned_off(&format!("{apparmor} && {unload}")),
        true => return turned_off(apparmor),
        false if profile && said.contains("ermission") => return turned_off(&unload),
        false => {}
    }
    if set("kernel/unprivileged_userns_clone") == Some(0) {
        return turned_off("sudo sysctl -w kernel.unprivileged_userns_clone=1");
    }
    if set("user/max_user_namespaces") == Some(0) {
        return turned_off("sudo sysctl -w user.max_user_namespaces=15000");
    }
    let said = said.lines().rfind(|l| !l.trim().is_empty());
    Why {
        reason: match said {
            Some(said) => format!(
                "bwrap cannot make one here: {}.",
                said.trim_end_matches('.')
            ),
            None => "bwrap cannot make one here, and does not say why.".into(),
        },
        help: None,
    }
}

/// How the packages of this system bring `name`.
fn absent(name: &str) -> Why {
    let package = if name == "bwrap" {
        "bubblewrap"
    } else {
        "util-linux"
    };
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    Why {
        reason: format!("I need the program {name} for it, and it is not installed."),
        help: Some(match install(&release, package) {
            Some(command) => format!("Install it with `{command}`."),
            None => format!("Install the package {package}."),
        }),
    }
}

fn install(release: &str, package: &str) -> Option<String> {
    let value = |key: &str| {
        let line = release.lines().find_map(|l| l.strip_prefix(key))?;
        Some(line.trim_matches(['"', '\'']))
    };
    let own = value("ID=").into_iter();
    let ids = own.chain(value("ID_LIKE=").unwrap_or_default().split_whitespace());
    let with = ids.into_iter().find_map(|id| match id {
        "arch" => Some("pacman -S"),
        "debian" | "ubuntu" => Some("apt install"),
        "fedora" | "rhel" | "centos" => Some("dnf install"),
        "suse" | "opensuse" => Some("zypper install"),
        "alpine" => Some("apk add"),
        "void" => Some("xbps-install"),
        _ => None,
    })?;
    Some(format!("sudo {with} {package}"))
}

fn runs(file: &Path) -> bool {
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn in_path(name: &str) -> impl Iterator<Item = PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    let name = name.to_owned();
    { dirs }
        .into_iter()
        .filter(|d| d.is_absolute())
        .map(move |d| d.join(&name))
        .filter(|file| runs(file))
}

/// `name` from the user's path, by its real path: the first that nobody with the user's rights can
/// replace. `Err`: there is none, or only ones that can be.
fn trusted(name: &str) -> Result<PathBuf, Option<PathBuf>> {
    let mut theirs = None;
    for file in in_path(name) {
        let Ok(real) = file.canonicalize() else {
            continue;
        };
        if !real.ancestors().any(open_to_us) {
            // a program that goes by several names finds out by which it was called
            let own = real.file_name() == Some(OsStr::new(name));
            let fixed = !own && !file.ancestors().any(open_to_us);
            return Ok(if fixed { file } else { real });
        }
        theirs.get_or_insert(file);
    }
    Err(theirs)
}

/// The program a command names, as the system would find it for one that starts in `dir`.
pub(crate) fn find(program: impl AsRef<Path>, dir: &Path) -> Option<PathBuf> {
    let program = program.as_ref();
    if program.components().count() > 1 {
        let file = dir.join(program);
        return runs(&file).then_some(file);
    }
    in_path(program.to_str()?).next()
}

/// Copies of the files that the system's ssh settings include. Behind the shield the files of the
/// system seem to belong to nobody, and ssh takes only those of root or of the user.
fn ssh(place: &Place) -> std::io::Result<Vec<(PathBuf, PathBuf)>> {
    const TOP: &str = "/etc/ssh/ssh_config";
    let (mut look, mut found) = (vec![PathBuf::from(TOP)], Vec::<PathBuf>::new());
    // those that include each other, or no end of them, are not followed for ever
    while let Some(file) = look.pop().filter(|_| found.len() < 64) {
        for file in included(&std::fs::read_to_string(file).unwrap_or_default()) {
            if !found.contains(&file) {
                found.push(file.clone());
                look.push(file);
            }
        }
    }
    let mut out = Vec::new();
    for (n, file) in found.into_iter().enumerate() {
        if let Ok(bytes) = std::fs::read(&file) {
            out.push((place.file(&format!("ssh-{n}"), &bytes)?, file));
        }
    }
    Ok(out)
}

/// The files that lines of ssh settings include, by their real paths.
fn included(text: &str) -> Vec<PathBuf> {
    let lines = text.lines().map(str::trim_start);
    let named = lines.filter_map(|line| {
        let (word, rest) = line.split_once(|c: char| c.is_whitespace() || c == '=')?;
        word.eq_ignore_ascii_case("include").then_some(rest)
    });
    let mut out = Vec::new();
    for pattern in named.flat_map(str::split_whitespace) {
        let pattern = Path::new("/etc/ssh").join(pattern.trim_matches('"'));
        let (Some(dir), Some(name)) = (pattern.parent(), pattern.file_name()) else {
            continue;
        };
        let name = name.to_string_lossy();
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| fits(&name, &e.file_name().to_string_lossy()))
            .filter_map(|e| e.path().canonicalize().ok())
            .collect();
        files.sort();
        out.extend(files);
    }
    out
}

/// Whether `name` is one that `pattern` means, by its first `*`: the settings know no more.
fn fits(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        Some((head, tail)) => {
            name.len() >= head.len() + tail.len() && name.starts_with(head) && name.ends_with(tail)
        }
        None => pattern == name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_tells_what_bars_the_shield() {
        let apparmor = ("kernel/apparmor_restrict_unprivileged_userns", 1);
        let clone = ("kernel/unprivileged_userns_clone", 0);
        let none = ("user/max_user_namespaces", 0);
        let (allow, unload) = (
            "`sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0",
            "sudo apparmor_parser -R /etc/apparmor.d/bwrap-userns-restrict`",
        );
        let both = format!("{allow} && {unload}");
        for (inside, profile, set, says) in [
            (false, false, vec![apparmor], &*format!("{allow}`")),
            (false, true, vec![apparmor], &both),
            (false, true, vec![], &format!("`{unload}")),
            (false, false, vec![clone], "unprivileged_userns_clone=1`"),
            (false, false, vec![none], "max_user_namespaces=15000`"),
            (true, false, vec![none], "behind a shield already"),
            (true, true, vec![apparmor, none], "behind a shield already"),
            (true, false, vec![apparmor], &format!("{allow}`")),
            (false, false, vec![], "one here: bwrap: No permissions."),
        ] {
            let value = |name: &str| set.iter().find(|s| s.0 == name).map(|s| s.1);
            let why = barred_by("so\nbwrap: No permissions.\n", inside, profile, value);
            let why = why.to_string();
            assert!(why.contains(says), "{inside} {profile} {set:?}: {why}");
        }
    }

    /// The script, run where nothing is kept, and told that all of it is.
    #[test]
    fn a_trial_says_what_stays_open() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        for (name, text) in [("ledger", ""), ("keys", "k"), ("auth.json", "k")] {
            std::fs::write(at(name), text).unwrap();
        }
        let kept = [
            Keep::File(at("ledger")),
            Keep::Secret(at("keys")),
            Keep::Settings(dir.path().into(), Vec::new()),
            Keep::File(at("none")),
        ];
        let attempts = attempts(&kept);
        let out = std::process::Command::new("sh")
            .args(["-c", &script(&attempts), "sh"])
            .args(kept.iter().map(Keep::path))
            .output()
            .unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        let open = judge(&attempts, &said).unwrap_err();
        let path = |name: &str| at(name).display().to_string();
        let mut all = vec![
            format!("{} can be changed", path("ledger")),
            format!("{} can be read", path("keys")),
            format!("{} can be changed", dir.path().display()),
            format!("{} can be read", path("auth.json")),
        ];
        // unless this runs behind a shield itself
        if std::fs::read_to_string("/proc/sys/user/max_user_namespaces").unwrap() != "0\n" {
            all.insert(
                0,
                "a command can make itself another view of the files".into(),
            );
        }
        assert_eq!(open, all.join(", "));
        assert_eq!(judge(&attempts, "tried\n"), Ok(()));
        for cut in ["", "0\n", "tried\n1\n", "x\ntried\n", "99\ntried\n"] {
            assert!(judge(&attempts, cut).unwrap_err().contains("its end"));
        }
    }

    #[test]
    fn the_way_to_get_it_fits_the_system() {
        for (release, command) in [
            ("NAME=\"x\"\nID=arch\n", Some("sudo pacman -S bubblewrap")),
            (
                "ID=pop\nID_LIKE=\"ubuntu debian\"\n",
                Some("sudo apt install bubblewrap"),
            ),
            (
                "ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n",
                Some("sudo dnf install bubblewrap"),
            ),
            ("ID=other\n", None),
            ("", None),
        ] {
            assert_eq!(install(release, "bubblewrap").as_deref(), command);
        }
    }

    #[test]
    fn the_ssh_settings_that_are_included_are_found() {
        assert!(fits("*.conf", "20-x.conf") && !fits("*.conf", "x.txt"));
        assert!(fits("a*b", "ab") && !fits("ab*ba", "aba") && fits("one", "one"));
        assert_eq!(included("Host x\n  User y\n#Include *.conf\n").len(), 0);
    }
}
