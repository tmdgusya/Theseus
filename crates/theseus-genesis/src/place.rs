//! Which folder of a project is its World's. A folder that has the name may be somebody else's: a
//! game keeps its maps in `world/`. So a World is known by what its page says, by what the ledger
//! has read or agreed to there, and by what git has, and never by a folder that is only there.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use rusqlite::{Connection, OpenFlags};
use theseus_lang::{Lang, Phrase};
use theseus_ledger::files;
use theseus_shield::Shield;

use crate::store::recall;

/// Where a project's World goes; the second when the first cannot take it.
pub const WORLDS: [&str; 2] = ["world", "theseus-world"];
const PAGE: &str = "world.md";

/// The page says that it is a World's.
fn says_world(page: &[u8]) -> bool {
    // a page that is not all UTF-8 still says what it is
    let text = String::from_utf8_lossy(page);
    let mut lines = text.lines();
    lines.next().is_some_and(|l| l.trim_end() == "---")
        && lines
            .take_while(|l| l.trim_end() != "---")
            .filter_map(|l| l.strip_prefix("type:"))
            .any(|ty| ty.trim().trim_matches(['"', '\'']) == "World")
}

/// The folder holds a World: a `world.md` that says it is one.
pub fn is_world(dir: &Path) -> bool {
    files::read(dir.join(PAGE)).is_ok_and(|page| says_world(&page))
}

/// Why an agreement cannot write its pages into a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// It is a file.
    File,
    OtherFiles,
    /// Git ignores it.
    Ignored,
}

impl Taken {
    pub fn said(self, lang: Lang) -> &'static str {
        match self {
            Taken::File => lang.first.a_file,
            Taken::OtherFiles => lang.first.other_files,
            Taken::Ignored => lang.first.ignored,
        }
    }

    /// The same of the folder called `name`.
    pub fn of(self, name: &str, lang: Lang) -> String {
        match self {
            Taken::File => lang.first.is_file(&name),
            Taken::OtherFiles => lang.first.has_files(&name),
            Taken::Ignored => lang.first.is_ignored(&name),
        }
    }
}

/// An agreement can write its pages into the folder `world`. `Err`: why not.
pub fn room(world: &Path) -> Result<(), Taken> {
    // what an agreement had written when it was cut off is a World's too
    let begun =
        || !world.join(PAGE).exists() && crate::ship::RULES.iter().any(|p| world.join(p).is_file());
    if world.is_file() {
        return Err(Taken::File);
    }
    let empty = match std::fs::read_dir(world) {
        Ok(mut files) => files.next().is_none(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    };
    if !empty && !is_world(world) && !begun() {
        return Err(Taken::OtherFiles);
    }
    // the nearest folder there is, for `world` itself may not be
    let at = world.ancestors().skip(1).find(|d| d.is_dir());
    let page = std::path::absolute(world.join(PAGE)).unwrap_or_else(|_| world.join(PAGE));
    let ignored = Shield::ours()
        .git()
        .arg("-C")
        .arg(at.unwrap_or(Path::new(".")))
        .args(["check-ignore", "--quiet"])
        .arg(page)
        .output()
        .is_ok_and(|o| o.status.success());
    match ignored {
        true => Err(Taken::Ignored),
        false => Ok(()),
    }
}

/// [`room`] in words for the person: `Err` says why no goal can begin here, and what helps.
pub fn berth(world: &Path) -> Result<(), Phrase> {
    let Err(why) = room(world) else {
        return Ok(());
    };
    let shown = |p: &Path| p.display().to_string().trim_end_matches('/').to_owned();
    let other = |n: &str| world.with_file_name(n);
    let [first, second] = WORLDS;
    let named = |n: &str| world.file_name().is_some_and(|f| f == n);
    if named(first) && room(&other(second)).is_ok() {
        return Err(Phrase::with(|lang| {
            lang.first.berth_now(&why.of(first, lang), &second)
        }));
    }
    let too = named(second).then(|| room(&other(first)).err()).flatten();
    Err(Phrase::with(|lang| {
        let t = &lang.first;
        t.berth_neither(&match too {
            Some(too) if too == why => t.whys_same(&first, &second, &why.said(lang)),
            Some(too) => t.whys_both(&first, &second, &too.of(first, lang), &why.of(second, lang)),
            None => t.whys_one(&shown(world), &why.said(lang)),
        })
    }))
}

/// The folder in `project` that has its World although no page there says so, by what the ledger
/// at `db` knows. `None`: no World was ever read or agreed on here.
pub fn kept(db: &Path, project: &Path) -> Option<String> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    files::opened(db);
    // an answer before there was a World says so among its planks
    let sql = "SELECT world FROM runs WHERE world IS NOT NULL \
        AND coalesce(json_extract(plank_set, '$.world'), '') <> 'none' \
        GROUP BY world ORDER BY max(id) DESC";
    let read = |conn: &Connection| -> rusqlite::Result<Vec<String>> {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect()
    };
    let named = read(&conn).unwrap_or_default().into_iter().find_map(|at| {
        let at = PathBuf::from(at);
        let name = at.file_name()?.to_str()?;
        // the project may have been moved since
        let here = at.parent() == Some(project) || WORLDS.contains(&name);
        here.then(|| name.to_owned())
    });
    named.or_else(|| {
        recall(&conn).filter(|g| g.agreed.is_some())?;
        let has = |n: &&str, page: &str| project.join(n).join(page).is_file();
        // only Theseus gives a folder the second name
        let mut names = WORLDS.into_iter().rev();
        names
            .find(|n| has(n, PAGE) || crate::ship::RULES.iter().any(|p| has(n, p)))
            .map(str::to_owned)
    })
}

/// What the project whose World is kept in the folder `world` is called: by its own folder.
pub fn name(world: &Path) -> String {
    if files::read_to_string(world.join("world.md")).is_ok_and(|t| t == crate::STARTER) {
        // the ship that is in no project
        return "My ship".into();
    }
    let world = std::path::absolute(world).unwrap_or_else(|_| world.to_path_buf());
    let folder = world.parent().and_then(Path::file_name);
    folder.map_or_else(
        || "This project".into(),
        |f| f.to_string_lossy().into_owned(),
    )
}

/// Where git has the World of `folders`, relative to `at`, when the folder does not: `HEAD` when it
/// was only deleted or damaged here, then the branches, local ones first. With each, which folder.
pub(crate) fn in_git(at: &Path, folders: &[&Path]) -> Vec<(String, usize)> {
    let git = |args: &[&str]| {
        let mut git = Shield::ours().git();
        git.arg("-C").arg(at).args(args);
        git
    };
    let refs = git(&[
        "for-each-ref",
        "--format=%(refname:short)",
        "refs/heads",
        "refs/remotes",
    ])
    .output();
    let Some(refs) = refs.ok().filter(|o| o.status.success()) else {
        return Vec::new();
    };
    let refs = String::from_utf8_lossy(&refs.stdout).into_owned();
    let asked: Vec<(&str, usize)> = std::iter::once("HEAD")
        .chain(refs.lines())
        .flat_map(|name| (0..folders.len()).map(move |i| (name, i)))
        .collect();
    let ask: String = asked
        .iter()
        .map(|(name, i)| format!("{name}:./{}\n", folders[*i].join(PAGE).display()))
        .collect();
    let batch = git(&["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut batch) = batch else {
        return Vec::new();
    };
    let stdin = batch.stdin.take();
    // git answers while it is still being asked
    let writer = std::thread::spawn(move || stdin.map(|mut s| s.write_all(ask.as_bytes())));
    let out = batch.wait_with_output();
    let _ = writer.join();
    let out = out.map(|o| o.stdout).unwrap_or_default();
    let mut rest = out.as_slice();
    let mut found = Vec::new();
    for (name, i) in asked {
        // `<oid> blob <size>`, the page and a line end; or `<what was asked> missing`
        let Some(end) = rest.iter().position(|b| *b == b'\n') else {
            break;
        };
        let head = String::from_utf8_lossy(&rest[..end]).into_owned();
        rest = &rest[end + 1..];
        let mut words = head.rsplit(' ');
        let Some(size) = words.next().and_then(|n| n.parse::<usize>().ok()) else {
            continue;
        };
        if words.next() == Some("blob") && rest.get(..size).is_some_and(says_world) {
            found.push((name.to_owned(), i));
        }
        rest = rest.get(size + 1..).unwrap_or_default();
    }
    found
}

/// The first of [`WORLDS`] that git has a World in, on any branch of the repository at `top`.
pub fn committed(top: &Path) -> Option<&'static str> {
    let found = in_git(top, &WORLDS.map(Path::new));
    found.first().map(|(_, i)| WORLDS[*i])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(at: &Path, args: &[&str]) {
        let mut git = Shield::ours().git();
        git.arg("-C").arg(at);
        git.args(["-c", "user.name=t", "-c", "user.email=t@t"]);
        assert!(
            git.args(args).output().unwrap().status.success(),
            "{args:?}"
        );
    }

    #[test]
    fn a_goal_begins_only_where_its_pages_can_go() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let (first, second) = (d.join("world"), d.join("theseus-world"));
        assert_eq!(berth(&first), Ok(()));
        std::fs::create_dir(&first).unwrap();
        assert_eq!(room(&first), Ok(()));
        // what an agreement had written when it was cut off
        std::fs::create_dir(first.join("philosophy")).unwrap();
        std::fs::write(first.join("philosophy/what-wins.md"), "x").unwrap();
        assert_eq!(room(&first), Ok(()));
        // a page of a game, which says nothing of a World
        std::fs::write(first.join("world.md"), "# The realm of Zed\n").unwrap();
        assert_eq!(room(&first), Err(Taken::OtherFiles));
        let filled = berth(&first).unwrap_err();
        let filled = filled.en();
        assert!(filled.contains("Open me again") && filled.contains("theseus-world/"));
        assert_eq!(berth(&second), Ok(()));

        git(d, &["init", "--quiet"]);
        std::fs::write(d.join(".gitignore"), "theseus-world/\n").unwrap();
        assert_eq!(room(&second), Err(Taken::Ignored));
        assert_eq!(
            berth(&second).unwrap_err().en(),
            "I write what we agree on into world/ or theseus-world/, but world/ holds other files \
             and theseus-world/ is ignored by git. So no goal can begin here yet. Rename one, or \
             open me with --world and the name of a new folder."
        );
    }

    #[test]
    fn git_knows_a_world_by_its_page_and_not_by_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        git(d, &["init", "--quiet", "-b", "main"]);
        std::fs::create_dir(d.join("world")).unwrap();
        // larger than a pipe, and with lines that look like git's own
        let page = "HEAD:./x missing\n".repeat(20_000);
        std::fs::write(d.join("world/world.md"), page).unwrap();
        git(d, &["add", "."]);
        git(d, &["commit", "--quiet", "-m", "a game"]);
        assert_eq!(committed(d), None);
        git(d, &["switch", "--quiet", "-c", "ours"]);
        std::fs::create_dir(d.join("theseus-world")).unwrap();
        let page = "---\ntitle: Zed\ntype: World\n---\n";
        std::fs::write(d.join("theseus-world/world.md"), page).unwrap();
        git(d, &["add", "."]);
        git(d, &["commit", "--quiet", "-m", "a World"]);
        git(d, &["switch", "--quiet", "main"]);
        assert_eq!(committed(d), Some("theseus-world"));
        let found = in_git(d, &[Path::new("theseus-world")]);
        assert_eq!(found, [("ours".to_owned(), 0)]);
    }
}
