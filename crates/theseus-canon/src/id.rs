use std::borrow::Borrow;
use std::fmt;

/// A bundle-relative, `/`-separated, normalized path. OKF makes the path a concept's identity,
/// so this names concepts and every other file in the bundle.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConceptId(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a normalized bundle-relative path: {0:?}")]
pub struct InvalidId(pub String);

/// Where a relative link or relation target lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    Inside(ConceptId),
    /// Above the bundle root, as a path relative to it (`../spec/Canon.tla`).
    Outside(String),
}

impl ConceptId {
    pub fn new(path: &str) -> Result<Self, InvalidId> {
        let normalized = !path.is_empty()
            && !path.contains(['\\', '\0'])
            && path.split('/').all(|seg| !matches!(seg, "" | "." | ".."));
        if normalized {
            Ok(Self(path.to_owned()))
        } else {
            Err(InvalidId(path.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The containing directory, `""` at the bundle root.
    pub fn dir(&self) -> &str {
        self.0.rsplit_once('/').map_or("", |(dir, _)| dir)
    }

    pub fn file_name(&self) -> &str {
        self.0.rsplit_once('/').map_or(&self.0, |(_, name)| name)
    }

    /// `index.md` and `log.md` are reserved OKF files and need no `type`.
    pub fn is_reserved(&self) -> bool {
        matches!(self.file_name(), "index.md" | "log.md")
    }

    /// Resolves `target`, written relative to this file's directory (the OKF 0.3 path rule).
    pub fn resolve(&self, target: &str) -> Resolved {
        let mut segs: Vec<&str> = segments(self.dir()).collect();
        let mut above = 0;
        for seg in target.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    if segs.pop().is_none() {
                        above += 1;
                    }
                }
                seg => segs.push(seg),
            }
        }
        if above == 0 && !segs.is_empty() {
            Resolved::Inside(Self(segs.join("/")))
        } else {
            Resolved::Outside(format!("{}{}", "../".repeat(above), segs.join("/")))
        }
    }

    /// This path written relative to `from`'s directory, the form frontmatter and links use.
    pub fn relative_from(&self, from: &ConceptId) -> String {
        let base: Vec<&str> = segments(from.dir()).collect();
        let own: Vec<&str> = self.0.split('/').collect();
        let common = base.iter().zip(&own).take_while(|(a, b)| a == b).count();
        let ups = "../".repeat(base.len() - common);
        format!("{ups}{}", own[common..].join("/"))
    }
}

fn segments(dir: &str) -> impl Iterator<Item = &str> {
    dir.split('/').filter(|seg| !seg.is_empty())
}

impl fmt::Display for ConceptId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Borrow<str> for ConceptId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl std::str::FromStr for ConceptId {
    type Err = InvalidId;
    fn from_str(s: &str) -> Result<Self, InvalidId> {
        Self::new(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> ConceptId {
        ConceptId::new(s).unwrap()
    }

    #[test]
    fn resolves_relative_to_the_file_directory() {
        let at = id("architecture/overview.md");
        assert_eq!(
            at.resolve("../philosophy/charter.md"),
            Resolved::Inside(id("philosophy/charter.md"))
        );
        assert_eq!(
            at.resolve("./tui.md"),
            Resolved::Inside(id("architecture/tui.md"))
        );
        assert_eq!(
            at.resolve("../../spec/Canon.tla"),
            Resolved::Outside("../spec/Canon.tla".into())
        );
        assert_eq!(
            id("world.md").resolve("philosophy/charter.md"),
            Resolved::Inside(id("philosophy/charter.md"))
        );
    }

    #[test]
    fn writes_paths_back_relative() {
        let to = id("decisions/b.md");
        assert_eq!(
            to.relative_from(&id("architecture/a.md")),
            "../decisions/b.md"
        );
        assert_eq!(to.relative_from(&id("decisions/a.md")), "b.md");
        assert_eq!(to.relative_from(&id("log.md")), "decisions/b.md");
    }

    #[test]
    fn rejects_paths_that_are_not_normalized() {
        for bad in ["", "/abs.md", "a/../b.md", "./a.md", "a//b.md", "a\\b.md"] {
            assert!(ConceptId::new(bad).is_err(), "{bad}");
        }
    }
}
