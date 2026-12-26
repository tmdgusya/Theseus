//! The repository line that hull and keel changes land on. Every commit is made in a temporary
//! worktree, so the sovereign's own checkout is never touched, and the line moves only by a
//! compare-and-swap of its ref.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use theseus_shield::Shield;

use crate::model::{ImprovementId, Patch, Refusal};
use crate::{Error, Result};

/// Settings every git call runs with: Theseus's own identity, no signing, no hooks.
const CONFIG: [&str; 8] = [
    "-c",
    "user.name=Theseus",
    "-c",
    "user.email=theseus@localhost",
    "-c",
    "commit.gpgsign=false",
    "-c",
    "core.hooksPath=/dev/null",
];

pub struct Repo {
    root: PathBuf,
    line: String,
}

impl Repo {
    /// `line`: the branch improvements land on, such as `theseus/hull`. It must exist.
    pub fn new(root: impl Into<PathBuf>, line: &str) -> Repo {
        Repo {
            root: root.into(),
            line: line.to_owned(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn line(&self) -> &str {
        &self.line
    }

    fn line_ref(&self) -> String {
        format!("refs/heads/{}", self.line)
    }

    /// The commit the line is at.
    pub fn head(&self) -> Result<String> {
        git(
            &self.root,
            &[
                "rev-parse",
                "--verify",
                &format!("{}^{{commit}}", self.line_ref()),
            ],
            None,
        )
    }

    /// The branch that holds a patch's candidate commit.
    pub fn branch(id: ImprovementId) -> String {
        format!("improve/imp-{}", id.0)
    }

    /// The candidate: the patch applied on its base and committed on [`Repo::branch`]. Made
    /// once; later calls return the same commit.
    pub(crate) fn prepare(&self, id: ImprovementId, patch: &Patch, title: &str) -> Result<String> {
        let branch = format!("refs/heads/{}", Repo::branch(id));
        if let Ok(sha) = git(
            &self.root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{branch}^{{commit}}"),
            ],
            None,
        ) {
            return Ok(sha);
        }
        let tree = self.worktree(patch.base())?;
        git(
            tree.path(),
            &["apply", "--index", "--whitespace=nowarn"],
            Some(patch.diff()),
        )
        .map_err(|e| {
            Error::Git(format!(
                "{id}'s patch does not apply on {}: {e}",
                patch.base()
            ))
        })?;
        git(
            tree.path(),
            &["commit", "--quiet", "-m", &format!("{id}: {title}")],
            None,
        )?;
        let sha = git(tree.path(), &["rev-parse", "HEAD"], None)?;
        // The empty old value: create the branch, never move one that exists.
        git(&self.root, &["update-ref", &branch, &sha, ""], None)?;
        Ok(sha)
    }

    /// The paths a commit changed since `base`, renames as a delete and an add.
    pub(crate) fn touched(&self, base: &str, commit: &str) -> Result<Vec<String>> {
        let out = git(
            &self.root,
            &["diff", "--name-only", "--no-renames", "-z", base, commit],
            None,
        )?;
        Ok(out
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// A temporary worktree at `commit`, removed when dropped.
    pub(crate) fn worktree(&self, commit: &str) -> Result<Worktree> {
        let dir = tempfile::Builder::new()
            .prefix("theseus-improve-")
            .tempdir()?;
        let path = dir.path().join("tree");
        git(
            &self.root,
            &[
                "worktree",
                "add",
                "--detach",
                "--quiet",
                &path.to_string_lossy(),
                commit,
            ],
            None,
        )?;
        Ok(Worktree {
            root: self.root.clone(),
            path,
            _dir: dir,
        })
    }

    /// Moves the line from `base` to `candidate`. Already at `candidate`: nothing to do.
    /// Anywhere else: refused, since the patch was written on `base`.
    pub(crate) fn land(&self, base: &str, candidate: &str) -> Result<()> {
        let head = self.head()?;
        if head == candidate {
            return Ok(());
        }
        if head != base {
            return Err(Refusal::LineMoved {
                base: base.to_owned(),
                head,
            }
            .into());
        }
        git(
            &self.root,
            &["update-ref", &self.line_ref(), candidate, base],
            None,
        )?;
        Ok(())
    }

    /// Puts back what `commit` changed, with a new commit on the line; history stays. If the
    /// line's head already reverts `commit` (a rollback cut short), that head.
    pub(crate) fn revert(&self, commit: &str) -> Result<String> {
        let head = self.head()?;
        let message = git(&self.root, &["log", "-1", "--format=%B", &head], None)?;
        if message.contains(&format!("This reverts commit {commit}")) {
            return Ok(head);
        }
        let tree = self.worktree(&head)?;
        git(tree.path(), &["revert", "--no-edit", commit], None)?;
        let sha = git(tree.path(), &["rev-parse", "HEAD"], None)?;
        git(
            &self.root,
            &["update-ref", &self.line_ref(), &sha, &head],
            None,
        )?;
        Ok(sha)
    }
}

pub(crate) struct Worktree {
    root: PathBuf,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

impl Worktree {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        let _ = git(
            &self.root,
            &[
                "worktree",
                "remove",
                "--force",
                &self.path.to_string_lossy(),
            ],
            None,
        );
    }
}

fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> Result<String> {
    let mut child = Shield::ours()
        .git_in(dir)
        .args(CONFIG)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::Git(format!("cannot run git: {e}")))?;
    if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
        pipe.write_all(input.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(Error::Git(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
