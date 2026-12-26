//! `fs.list`: the paths a glob names, without what is not the project's own work.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use serde_json::{Value, json};
use theseus_ledger::files;
use theseus_script::ScriptError;

use crate::effects::{str_arg, type_error};
use crate::registry::Call;

/// Where git and Theseus keep their own files.
const KEPT_ASIDE: [&str; 2] = [".git", ".theseus"];

/// Most names of what was left out that are told.
const TOLD: usize = 8;

/// The paths `glob` names. What git and Theseus keep for themselves and what a `.gitignore` names
/// is left out and told, unless the glob begins with its path.
pub fn fs_list(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let pattern = str_arg(args, 0, "fs.list(glob)")?;
    let whole = match call.dir {
        Some(dir) if !Path::new(pattern).is_absolute() => {
            format!(
                "{}/{pattern}",
                glob::Pattern::escape(&dir.to_string_lossy())
            )
        }
        _ => pattern.to_owned(),
    };
    let paths = glob::glob(&whole).map_err(|e| type_error(format!("bad glob {pattern:?}: {e}")))?;
    let here = match call.dir {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir().unwrap_or_default(),
    };
    let aside = Aside::of(&here, pattern);
    let (mut found, mut left) = (Vec::new(), BTreeSet::new());
    for p in paths.filter_map(Result::ok) {
        if let Some(out) = aside.as_ref().and_then(|a| a.holds(&here.join(&p))) {
            left.insert(out);
            continue;
        }
        // named as they would be there
        let near = call.dir.filter(|_| whole != pattern);
        let shown = near.and_then(|dir| p.strip_prefix(dir).ok()).unwrap_or(&p);
        found.push(shown.to_string_lossy().into_owned());
    }
    found.sort();
    if !left.is_empty() {
        let mut names: Vec<_> = left.iter().take(TOLD).cloned().collect();
        if left.len() > TOLD {
            names.push(format!("{} more", left.len() - TOLD));
        }
        call.note(format!(
            "fs.list({pattern:?}) left out what git, Theseus or a .gitignore sets aside: {}. To see it, begin the glob with its path.",
            names.join(", ")
        ));
    }
    Ok(json!(found))
}

/// What is left out of the paths below one folder.
struct Aside {
    /// The folder the glob begins in, before its first wildcard: as the glob names it, and as it is.
    named: PathBuf,
    base: PathBuf,
    /// The folder names are told from.
    here: PathBuf,
    /// The outermost folder whose `.gitignore` counts.
    top: PathBuf,
    rules: RefCell<HashMap<PathBuf, Gitignore>>,
    seen: RefCell<HashMap<PathBuf, bool>>,
}

impl Aside {
    /// `None` when nothing is left out: the pattern names one path, or begins inside of what is
    /// set aside, which is asking for it.
    fn of(here: &Path, pattern: &str) -> Option<Aside> {
        let mut parts = Path::new(pattern).components().peekable();
        let mut named = here.to_path_buf();
        let plain = |c: &Component<'_>| {
            !c.as_os_str()
                .to_string_lossy()
                .contains(['*', '?', '[', ']'])
        };
        while let Some(part) = parts.next_if(plain) {
            named.push(part);
        }
        parts.peek()?;
        let base = named.canonicalize().ok()?;
        let here = here.canonicalize().ok()?;
        let repository = base.ancestors().find(|dir| dir.join(".git").exists());
        let inside = base.starts_with(&here);
        let own = if inside { &here } else { &base };
        let mut aside = Aside {
            named,
            top: repository.unwrap_or(own).to_path_buf(),
            base: base.clone(),
            here: here.clone(),
            rules: RefCell::default(),
            seen: RefCell::default(),
        };
        // a project inside of what another repository ignores is a project all the same
        if inside && aside.first_out(&here).is_some() {
            aside.top.clone_from(&here);
        }
        aside.first_out(&base).is_none().then_some(aside)
    }

    /// What is set aside that `path`, one the glob found, is or is in.
    fn holds(&self, path: &Path) -> Option<String> {
        let path = self.base.join(path.strip_prefix(&self.named).ok()?);
        let out = self.first_out(&path)?;
        let shown = out.strip_prefix(&self.here).unwrap_or(&out);
        Some(shown.to_string_lossy().into_owned())
    }

    /// The first folder or file on the way from the top to `path` that is set aside.
    fn first_out(&self, path: &Path) -> Option<PathBuf> {
        let mut on = self.top.clone();
        for part in path.strip_prefix(&self.top).ok()?.components() {
            on.push(part);
            let known = self.seen.borrow().get(&on).copied();
            let out = known.unwrap_or_else(|| {
                let out = self.is_out(&on);
                self.seen.borrow_mut().insert(on.clone(), out);
                out
            });
            if out {
                return Some(on);
            }
        }
        None
    }

    fn is_out(&self, path: &Path) -> bool {
        if KEPT_ASIDE.iter().any(|name| path.ends_with(name)) {
            return true;
        }
        let is_dir = path.is_dir();
        let mut rules = self.rules.borrow_mut();
        let around = path.ancestors().skip(1);
        for dir in around.take_while(|dir| dir.starts_with(&self.top)) {
            let rules = rules
                .entry(dir.to_path_buf())
                .or_insert_with(|| rules_in(dir));
            // the file nearest to it has the last word
            match rules.matched(path, is_dir) {
                Match::Ignore(_) => return true,
                Match::Whitelist(_) => return false,
                Match::None => {}
            }
        }
        false
    }
}

/// What the `.gitignore` in `dir` says.
fn rules_in(dir: &Path) -> Gitignore {
    let bytes = files::read(dir.join(".gitignore")).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let mut rules = GitignoreBuilder::new(dir);
    for line in text.trim_start_matches('\u{feff}').lines() {
        // a line that is no rule takes none of the others away
        let _ = rules.add_line(None, line);
    }
    rules.build().unwrap_or_else(|_| Gitignore::empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_inside_of_what_another_repository_ignores_is_listed_as_any_other() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path();
        let here = outer.join("scratch/pears");
        for folder in [
            outer.join(".git"),
            here.join(".theseus"),
            here.join("src"),
            here.join("tmp"),
        ] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(outer.join(".gitignore"), "scratch\n").unwrap();
        std::fs::write(here.join(".gitignore"), "tmp\n").unwrap();
        let aside = Aside::of(&here, "**/*").unwrap();
        let holds = |name: &str| aside.holds(&here.join(name));
        assert_eq!(holds("src"), None);
        assert_eq!(holds(".theseus/x").as_deref(), Some(".theseus"));
        assert_eq!(holds("tmp").as_deref(), Some("tmp"));
        // from outside, all of it is one thing that is ignored
        let above = Aside::of(outer, "./**/*").unwrap();
        let held = above.holds(&here.join("src"));
        assert_eq!(held.as_deref(), Some("scratch"));
        // up and down again is the same place
        let around = Aside::of(&here, "../pears/*").unwrap();
        let held = around.holds(&here.join("../pears/tmp"));
        assert_eq!(held.as_deref(), Some("tmp"));
    }
}
