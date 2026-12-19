//! Stamps the binary with the commit it was built from (`THESEUS_GIT_SHA`), `-dirty` when the
//! work tree had uncommitted changes, `unknown` outside git. It is the `binary` plank.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn main() {
    let sha = git(&["rev-parse", "--short=12", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let dirty =
        git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    println!(
        "cargo:rustc-env=THESEUS_GIT_SHA={sha}{}",
        if dirty { "-dirty" } else { "" }
    );
    for path in ["../../.git/HEAD", "../../.git/index", "../../crates"] {
        println!("cargo:rerun-if-changed={path}");
    }
}
