use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use serde::Deserialize;
use serde_yaml_ng::Value;
use theseus_lang::{Lang, Phrase};
use theseus_ledger::files;

use crate::id::{ConceptId, Resolved};
use crate::measure::{self, Measure};
use crate::way::{ALL_WORK, Way};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Draft,
    Stable,
    Deprecated,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Verification {
    pub by: String,
    pub at: String,
}

/// A typed edge from `theseus.relations`, its target resolved to a bundle path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relation {
    pub rel: String,
    pub to: ConceptId,
}

/// One `.md` file with frontmatter.
#[derive(Clone, Debug)]
pub struct Concept {
    pub id: ConceptId,
    pub ty: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<Status>,
    pub verified: Vec<Verification>,
    pub relations: Vec<Relation>,
    pub superseded_by: Option<ConceptId>,
    /// `theseus.horizon` on a Goal: `vision | epoch | voyage`.
    pub horizon: Option<String>,
    /// `theseus.vision` on a World, in one sentence.
    pub vision: Option<String>,
    /// `theseus.state` on a Goal: `active`, `done`, `abandoned` and so on; absent, it is active.
    pub state: Option<String>,
    /// `theseus.due` on a Goal, as written: a date.
    pub due: Option<String>,
    /// `theseus.measures` on a Goal.
    pub measures: Vec<Measure>,
    /// The rule a `Way` says. Whether work is held to it only the ledger knows.
    pub way: Option<Way>,
    text: String,
    body_start: usize,
}

impl Concept {
    /// `text` as the page `id`; `None` when it is no concept.
    pub fn parse(id: &ConceptId, text: &str) -> Option<Concept> {
        match parse(id, text.to_owned(), &mut Vec::new()) {
            Parsed::Concept(c) => Some(*c),
            _ => None,
        }
    }

    /// The whole file as it sits on disk.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn body(&self) -> &str {
        &self.text[self.body_start..]
    }

    pub fn is_type(&self, ty: &str) -> bool {
        self.ty.as_deref() == Some(ty)
    }

    /// The top of Ariadne's thread: a World (which carries the vision) or a vision-horizon Goal.
    pub fn is_vision(&self) -> bool {
        self.is_type("World")
            || self.is_type("Vision")
            || (self.is_type("Goal") && self.horizon.as_deref() == Some("vision"))
    }

    /// A Goal that was reached or dropped: no new work is for it (Goals.tla). One whose page was
    /// retired was dropped for good, as `/goal drop` did before a goal had a state.
    pub fn is_over(&self) -> bool {
        let over = matches!(self.state.as_deref(), Some("done" | "abandoned"));
        self.is_type("Goal") && (over || self.status == Some(Status::Deprecated))
    }

    /// Charter article 1: the identity layer, the Vision and the rules the user keeps change only
    /// with a human's approval (Canon.tla `HumanOnly`).
    pub fn is_sovereign(&self) -> bool {
        const IDENTITY: [&str; 5] = ["Principle", "Charter", "Non-Goal", "Philosophy", "World"];
        self.is_vision() || self.is_way() || IDENTITY.iter().any(|ty| self.is_type(ty))
    }

    /// A rule for how work is done, which only the user's own pick makes.
    pub fn is_way(&self) -> bool {
        self.is_type("Way")
    }

    /// It says what the sovereign wants, and is true because they want it (Canon.tla `Wants`): their
    /// approval verifies it. Everything else claims that something is so, which wanting cannot make
    /// true.
    pub fn is_wanted(&self) -> bool {
        self.is_sovereign() || self.is_type("Goal")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Diagnostic {
    BadFrontmatter {
        id: ConceptId,
        error: Phrase,
    },
    MissingType {
        id: ConceptId,
    },
    DanglingRelation {
        id: ConceptId,
        rel: String,
        to: String,
    },
    BrokenLink {
        id: ConceptId,
        target: String,
    },
    /// A `Way` without the words that are the rule.
    WordlessWay {
        id: ConceptId,
    },
}

impl Diagnostic {
    pub fn said(&self, lang: Lang) -> String {
        let t = &lang.canon;
        match self {
            Self::BadFrontmatter { id, error } => t.bad_header(id, &error.is(lang)),
            Self::MissingType { id } => t.no_type(id),
            Self::DanglingRelation { id, rel, to } => t.no_target(id, rel, to),
            Self::WordlessWay { id } => t.wordless(id),
            Self::BrokenLink { id, target } => t.no_link(id, target),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.said(Lang::En))
    }
}

/// Something worth a look that does not make the bundle invalid. Unlike a [`Diagnostic`], a
/// warning never blocks a write.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Warning {
    /// A `theseus.relations` entry whose `rel` neither the core vocabulary nor the World's own
    /// `ontology/relations.md` defines.
    UnknownRelation { id: ConceptId, rel: String },
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownRelation { id, rel } => {
                write!(f, "{id}: relation `{rel}` is not in the vocabulary")
            }
        }
    }
}

/// The relation vocabulary every World shares, as Theseus's own World defines it in
/// `ontology/relations.md`: each `rel` and the inverse the Index generates.
const CORE_RELATIONS: [&str; 28] = [
    "serves",
    "served_by",
    "embodies",
    "embodied_by",
    "grounded_in",
    "grounds",
    "derived_from",
    "derives",
    "is_a",
    "has_instance",
    "extends",
    "extended_by",
    "part_of",
    "has_part",
    "depends_on",
    "blocks",
    "evidences",
    "evidenced_by",
    "contradicts",
    "threatens",
    "threatened_by",
    "mitigates",
    "mitigated_by",
    "produces",
    "produced_by",
    "governed_by",
    "formalizes",
    "formalized_by",
];

/// Where a World adds to the vocabulary, as rows of a table.
const VOCABULARY: &str = "ontology/relations.md";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: ConceptId,
    pub rel: String,
    pub to: ConceptId,
}

/// An OKF bundle in memory: every file, the concepts, and the typed graph in both directions.
#[derive(Clone, Debug)]
pub struct Bundle {
    root: PathBuf,
    files: BTreeSet<ConceptId>,
    concepts: BTreeMap<ConceptId, Concept>,
    /// `.md` files without frontmatter (`index.md`, `log.md`); their links are still checked.
    plain: BTreeMap<ConceptId, String>,
    problems: Vec<Diagnostic>,
    edges: Vec<Edge>,
    outgoing: BTreeMap<ConceptId, Vec<usize>>,
    incoming: BTreeMap<ConceptId, Vec<usize>>,
}

impl Bundle {
    pub fn load(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        let mut files = BTreeSet::new();
        walk(&root, "", &mut files)?;
        let mut markdown = BTreeMap::new();
        let mut unread = Vec::new();
        for id in files.iter().filter(|id| id.as_str().ends_with(".md")) {
            match files::read_to_string(root.join(id.as_str())) {
                Ok(text) => {
                    markdown.insert(id.clone(), text);
                }
                // one file that cannot be read is that file's problem, not the World's
                Err(e) => unread.push(Diagnostic::BadFrontmatter {
                    id: id.clone(),
                    error: match e.kind() {
                        io::ErrorKind::InvalidData => Phrase::of(|l| l.canon.not_text),
                        _ => e.into(),
                    },
                }),
            }
        }
        let mut bundle = Self::build(root, files, markdown);
        bundle.problems.extend(unread);
        Ok(bundle)
    }

    /// The files that are left out because they cannot be read, and what is wrong with each.
    pub fn unreadable(&self) -> impl Iterator<Item = (&ConceptId, &Phrase)> {
        self.problems.iter().filter_map(|p| match p {
            Diagnostic::BadFrontmatter { id, error } => Some((id, error)),
            _ => None,
        })
    }

    /// What is wrong with the World's own page, `world.md`, when it is there and nothing in the
    /// bundle says what the World is for.
    pub fn broken_page(&self) -> Option<Phrase> {
        let page = |id: &ConceptId| id.as_str() == "world.md";
        if let Some((_, why)) = self.unreadable().find(|(id, _)| page(id)) {
            return Some(why.clone());
        }
        let said = |c: &Concept| c.is_type("World") || c.is_vision();
        (self.files.iter().any(page) && !self.concepts().any(said))
            .then(|| Phrase::of(|l| l.canon.no_purpose))
    }

    /// The bundle of a World nobody has written yet: `root` need not exist.
    pub fn empty(root: impl Into<PathBuf>) -> Self {
        Self::build(root.into(), BTreeSet::new(), BTreeMap::new())
    }

    /// Builds a bundle from file contents alone; `root` is only consulted for links that leave it.
    pub(crate) fn build(
        root: PathBuf,
        files: BTreeSet<ConceptId>,
        markdown: BTreeMap<ConceptId, String>,
    ) -> Self {
        let mut bundle = Self {
            root,
            files,
            concepts: BTreeMap::new(),
            plain: BTreeMap::new(),
            problems: Vec::new(),
            edges: Vec::new(),
            outgoing: BTreeMap::new(),
            incoming: BTreeMap::new(),
        };
        for (id, text) in markdown {
            match parse(&id, text, &mut bundle.problems) {
                Parsed::Concept(concept) => {
                    bundle.concepts.insert(id, *concept);
                }
                Parsed::Plain(text) => {
                    if !id.is_reserved() {
                        bundle
                            .problems
                            .push(Diagnostic::MissingType { id: id.clone() });
                    }
                    bundle.plain.insert(id, text);
                }
                Parsed::Broken => {}
            }
        }
        for concept in bundle.concepts.values() {
            let superseded = concept.superseded_by.iter().map(|to| ("superseded_by", to));
            let typed = concept.relations.iter().map(|r| (r.rel.as_str(), &r.to));
            for (rel, to) in typed.chain(superseded) {
                let at = bundle.edges.len();
                bundle.edges.push(Edge {
                    from: concept.id.clone(),
                    rel: rel.to_owned(),
                    to: to.clone(),
                });
                bundle
                    .outgoing
                    .entry(concept.id.clone())
                    .or_default()
                    .push(at);
                bundle.incoming.entry(to.clone()).or_default().push(at);
            }
        }
        bundle
    }

    /// The same bundle with one markdown file written or replaced.
    pub(crate) fn with(&self, id: &ConceptId, text: String) -> Self {
        let mut files = self.files.clone();
        files.insert(id.clone());
        let mut markdown: BTreeMap<ConceptId, String> = self
            .concepts
            .values()
            .map(|c| (c.id.clone(), c.text.clone()))
            .chain(
                self.plain
                    .iter()
                    .map(|(id, text)| (id.clone(), text.clone())),
            )
            .collect();
        markdown.insert(id.clone(), text);
        Self::build(self.root.clone(), files, markdown)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn contains_file(&self, id: &str) -> bool {
        self.files.contains(id)
    }

    /// Current text of a markdown file, with or without frontmatter.
    pub fn markdown(&self, id: &str) -> Option<&str> {
        self.concepts
            .get(id)
            .map(Concept::text)
            .or_else(|| self.plain.get(id).map(String::as_str))
    }

    pub fn concepts(&self) -> impl Iterator<Item = &Concept> {
        self.concepts.values()
    }

    pub fn read(&self, id: &str) -> Option<&Concept> {
        self.concepts.get(id)
    }

    /// Every problem the bundle has: unparsable frontmatter, a non-reserved file without `type`,
    /// a relation whose target does not exist, and a relative link to `.md`/`.html`/`.tla` that
    /// does not resolve.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        let mut out = self.problems.clone();
        for c in self.concepts.values() {
            if c.ty.is_none() && !c.id.is_reserved() {
                out.push(Diagnostic::MissingType { id: c.id.clone() });
            }
            if c.is_way() && c.way.is_none() {
                out.push(Diagnostic::WordlessWay { id: c.id.clone() });
            }
        }
        for edge in &self.edges {
            if !self.files.contains(&edge.to) {
                out.push(Diagnostic::DanglingRelation {
                    id: edge.from.clone(),
                    rel: edge.rel.clone(),
                    to: edge.to.to_string(),
                });
            }
        }
        let pages = self
            .concepts
            .values()
            .map(|c| (&c.id, c.body()))
            .chain(self.plain.iter().map(|(id, t)| (id, t.as_str())));
        for (id, body) in pages {
            for target in checked_links(body) {
                let path = target.split(['#', '?']).next().unwrap_or_default();
                let resolves = match id.resolve(path) {
                    Resolved::Inside(to) => self.files.contains(&to),
                    Resolved::Outside(rel) => self.root.join(rel).exists(),
                };
                if !resolves {
                    out.push(Diagnostic::BrokenLink {
                        id: id.clone(),
                        target: target.to_owned(),
                    });
                }
            }
        }
        out.sort();
        out
    }

    /// What is worth a look but does not break the bundle: relations outside the vocabulary.
    pub fn warnings(&self) -> Vec<Warning> {
        let world = self
            .markdown(VOCABULARY)
            .into_iter()
            .flat_map(defined_relations);
        let defined: BTreeSet<&str> = CORE_RELATIONS.into_iter().chain(world).collect();
        let mut out: Vec<Warning> = self
            .concepts
            .values()
            .flat_map(|c| c.relations.iter().map(move |r| (c, r)))
            .filter(|(_, r)| !defined.contains(r.rel.as_str()))
            .map(|(c, r)| Warning::UnknownRelation {
                id: c.id.clone(),
                rel: r.rel.clone(),
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Concepts whose title, description, or body contain every whitespace-separated term,
    /// ignoring case. Title hits rank first, then description, then body.
    pub fn search(&self, query: &str) -> Vec<&Concept> {
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(u8, &Concept)> = Vec::new();
        for c in self.concepts.values() {
            let fields = [
                c.title.as_deref().unwrap_or(""),
                c.description.as_deref().unwrap_or(""),
                c.body(),
            ]
            .map(str::to_lowercase);
            if terms
                .iter()
                .all(|t| fields.iter().any(|f| f.contains(t.as_str())))
            {
                let rank = fields
                    .iter()
                    .position(|f| terms.iter().any(|t| f.contains(t.as_str())));
                hits.push((rank.unwrap_or(2) as u8, c));
            }
        }
        hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
        hits.into_iter().map(|(_, c)| c).collect()
    }

    /// Edges touching `id` in either direction, optionally only those of one `rel`.
    pub fn related(&self, id: &str, rel: Option<&str>) -> Vec<&Edge> {
        let out = self.outgoing.get(id).into_iter().flatten();
        let inc = self.incoming.get(id).into_iter().flatten();
        out.chain(inc)
            .map(|&at| &self.edges[at])
            .filter(|e| rel.is_none_or(|rel| e.rel == rel))
            .collect()
    }

    pub(crate) fn outgoing(&self, id: &str) -> impl Iterator<Item = &Edge> {
        self.outgoing
            .get(id)
            .into_iter()
            .flatten()
            .map(|&at| &self.edges[at])
    }

    pub(crate) fn incoming(&self, id: &str) -> impl Iterator<Item = &Edge> {
        self.incoming
            .get(id)
            .into_iter()
            .flatten()
            .map(|&at| &self.edges[at])
    }
}

/// The relation names a vocabulary table defines: the `code` spans in the first and last cell of
/// each row, the `rel` and its inverse.
fn defined_relations(text: &str) -> impl Iterator<Item = &str> {
    let rows = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix('|'));
    rows.flat_map(|row| {
        let cells: Vec<&str> = row.trim_end_matches('|').split('|').collect();
        let ends = [cells.first(), cells.last()].into_iter().flatten();
        ends.flat_map(|cell| cell.split('`').skip(1).step_by(2))
            .collect::<Vec<_>>()
    })
}

/// Hidden entries (`.git`, `.theseus`, temp files) are not part of the bundle.
fn walk(root: &Path, prefix: &str, files: &mut BTreeSet<ConceptId>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(prefix))? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if entry.file_type()?.is_dir() {
            walk(root, &path, files)?;
        } else if let Ok(id) = ConceptId::new(&path) {
            files.insert(id);
        }
    }
    Ok(())
}

enum Parsed {
    Concept(Box<Concept>),
    Plain(String),
    Broken,
}

#[derive(Default, Deserialize)]
struct Front {
    #[serde(rename = "type")]
    ty: Option<String>,
    title: Option<String>,
    description: Option<String>,
    status: Option<Status>,
    #[serde(default)]
    verified: Vec<Verification>,
    superseded_by: Option<String>,
    #[serde(default)]
    theseus: TheseusKeys,
}

#[derive(Default, Deserialize)]
struct TheseusKeys {
    #[serde(default)]
    relations: Vec<RawRelation>,
    horizon: Option<String>,
    // whatever is written in these, the concept stays readable
    #[serde(default)]
    vision: Value,
    // whatever is written in these three, the concept stays readable
    #[serde(default)]
    state: Value,
    #[serde(default)]
    due: Value,
    #[serde(default)]
    measures: Value,
    #[serde(default)]
    said: Value,
    #[serde(default)]
    means: Value,
    #[serde(default)]
    when: Value,
    #[serde(default)]
    said_in: Value,
}

#[derive(Deserialize)]
struct RawRelation {
    rel: String,
    to: String,
}

fn parse(id: &ConceptId, text: String, problems: &mut Vec<Diagnostic>) -> Parsed {
    let bad = |error: Phrase| Diagnostic::BadFrontmatter {
        id: id.clone(),
        error,
    };
    let (yaml, body_start) = match split_frontmatter(&text) {
        Frontmatter::None => return Parsed::Plain(text),
        Frontmatter::Unterminated => {
            problems.push(bad(Phrase::of(|l| l.canon.no_end)));
            return Parsed::Broken;
        }
        Frontmatter::Found { yaml, body_start } => (yaml, body_start),
    };
    let front: Front = if yaml.trim().is_empty() {
        Front::default()
    } else {
        match serde_yaml_ng::from_str(yaml) {
            Ok(front) => front,
            Err(e) => {
                problems.push(bad(e.to_string().into()));
                return Parsed::Broken;
            }
        }
    };
    let mut target = |rel: &str, to: &str| match id.resolve(to) {
        Resolved::Inside(to) => Some(to),
        Resolved::Outside(_) => {
            problems.push(Diagnostic::DanglingRelation {
                id: id.clone(),
                rel: rel.into(),
                to: to.into(),
            });
            None
        }
    };
    let relations = front
        .theseus
        .relations
        .iter()
        .filter_map(|r| {
            Some(Relation {
                rel: r.rel.clone(),
                to: target(&r.rel, &r.to)?,
            })
        })
        .collect();
    let superseded_by = front
        .superseded_by
        .as_deref()
        .and_then(|to| target("superseded_by", to));
    let keys = &front.theseus;
    let way = measure::text(&keys.said).filter(|_| front.ty.as_deref() == Some("Way"));
    let way = way.map(|said| Way {
        said,
        means: measure::text(&keys.means),
        when: measure::text(&keys.when).unwrap_or_else(|| ALL_WORK.to_owned()),
        said_in: measure::text(&keys.said_in),
    });
    Parsed::Concept(Box::new(Concept {
        id: id.clone(),
        ty: front.ty,
        title: front.title,
        description: front.description,
        status: front.status,
        verified: front.verified,
        relations,
        superseded_by,
        horizon: front.theseus.horizon,
        vision: measure::text(&front.theseus.vision),
        state: measure::text(&front.theseus.state),
        due: measure::text(&front.theseus.due),
        measures: measure::measures(&front.theseus.measures),
        way,
        text,
        body_start,
    }))
}

enum Frontmatter<'a> {
    None,
    Unterminated,
    Found { yaml: &'a str, body_start: usize },
}

fn split_frontmatter(text: &str) -> Frontmatter<'_> {
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return Frontmatter::None;
    };
    let open = text.len() - rest.len();
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Frontmatter::Found {
                yaml: &rest[..at],
                body_start: open + at + line.len(),
            };
        }
        at += line.len();
    }
    Frontmatter::Unterminated
}

/// Targets of inline markdown links that point at a relative `.md`, `.html`, or `.tla` file.
/// Fenced code blocks and inline code spans are not links.
fn checked_links(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in body.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        // Scans bytes but slices only next to ASCII `](` and `)`, so slices stay on char boundaries.
        let bytes = line.as_bytes();
        let mut in_code = false;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                in_code = !in_code;
            } else if !in_code && bytes[i] == b']' && bytes.get(i + 1) == Some(&b'(') {
                let inner = &line[i + 2..];
                let Some(end) = inner.find(')') else { break };
                let raw = inner[..end].trim();
                let target = match raw.strip_prefix('<') {
                    Some(angled) => angled.split('>').next().unwrap_or_default(),
                    None => raw.split_whitespace().next().unwrap_or_default(),
                };
                if is_checked(target) {
                    out.push(target);
                }
                i += 2 + end;
            }
            i += 1;
        }
    }
    out
}

fn is_checked(target: &str) -> bool {
    let path = target.split(['#', '?']).next().unwrap_or_default();
    let relative = !path.is_empty() && !path.starts_with('/') && !target.contains(':');
    relative
        && [".md", ".html", ".tla"]
            .iter()
            .any(|ext| path.ends_with(ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_scanner_skips_code_and_external_targets() {
        let body = "see [a](a.md) and [b](../b.html#x) and [w](https://x.org/y.md)\n\
                    `[c](c.md)` [d](<d e.md>) [f](f.tla \"title\") [g](#frag) [h](img.png)\n\
                    ```\n[z](z.md)\n```\n";
        assert_eq!(
            checked_links(body),
            ["a.md", "../b.html#x", "d e.md", "f.tla"]
        );
    }

    #[test]
    fn a_world_page_that_says_nothing_is_broken_and_an_absent_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("world.md");
        let broken = || {
            let bundle = Bundle::load(dir.path()).unwrap();
            bundle.broken_page().map(|why| why.en().to_owned())
        };
        assert_eq!(broken(), None);
        fs::write(&page, "nothing of the kind\n").unwrap();
        assert!(broken().unwrap().contains("no longer says"));
        fs::write(&page, b"---\ntype: World\n\xff").unwrap();
        assert!(broken().unwrap().contains("UTF-8"));
        fs::write(&page, "---\ntype: World\ntitle: Shop\n---\n").unwrap();
        assert_eq!(broken(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_page_that_leads_to_the_ledger_is_not_opened_and_the_others_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        fs::create_dir(at("world")).unwrap();
        fs::write(at("world/world.md"), "---\ntype: World\n---\n").unwrap();
        fs::write(at("l.db"), "---\ntype: Rule\n---\n").unwrap();
        std::os::unix::fs::symlink(at("l.db"), at("world/rule.md")).unwrap();
        files::opened(&at("l.db"));
        let bundle = Bundle::load(at("world")).unwrap();
        assert!(bundle.markdown("world.md").is_some());
        let unread: Vec<_> = bundle.unreadable().collect();
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0].0.as_str(), "rule.md");
        let db = at("l.db").canonicalize().unwrap();
        let why = Phrase::of(|l| l.os.is_ledger(&db.display()));
        assert_eq!(*unread[0].1, why);
    }
}
