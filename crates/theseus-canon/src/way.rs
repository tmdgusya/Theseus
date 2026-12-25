//! Rules the user keeps: how work is to be done from now on, in their own words. Each is a page of
//! the core type `Way`, written by the host from what they said and picked, never by a model. The
//! fields under `theseus:` are the rule; the body shows the same to whoever reads the page.

use serde_json::Value;

use crate::bundle::{Bundle, Concept, Status};
use crate::id::ConceptId;

/// `when` of a rule that holds for every piece of work.
pub const ALL_WORK: &str = "all work";
/// Where the pages are.
const DIR: &str = "always";
/// Longest title of a page, in characters.
const TITLE: usize = 72;

/// A rule as the user keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    /// The whole sentence they said.
    pub said: String,
    /// How Theseus takes it, when the sentence alone does not say it.
    pub means: Option<String>,
    /// [`ALL_WORK`], or what the work has to be for the rule to hold.
    pub when: String,
    /// The message they said it in: `talk/N`.
    pub said_in: Option<String>,
}

impl Way {
    pub fn for_all_work(&self) -> bool {
        self.when == ALL_WORK
    }

    /// The whole rule on one line, and whose words are whose.
    pub fn line(&self) -> String {
        let means = self.means.as_ref();
        let means = means.map_or_else(String::new, |m| format!(" Theseus takes it as: {m}"));
        format!("“{}”{means}", self.said)
    }

    /// The page of the rule. `serves`: what the project is for; `at`: now, in UTC.
    pub fn page(&self, id: &ConceptId, serves: &ConceptId, at: &str) -> String {
        let quoted = |text: &str| Value::from(text).to_string();
        let mut title: String = self.said.chars().take(TITLE).collect();
        if title.len() < self.said.len() {
            title.push('…');
        }
        let field = |name: &str, text: &Option<String>| {
            let text = text.as_deref();
            text.map_or_else(String::new, |t| format!("  {name}: {}\n", quoted(t)))
        };
        let holds = match self.for_all_work() {
            true => "It holds for all work.".to_owned(),
            false => format!("It holds when {}.", prose(&self.when)),
        };
        let said_in = self.said_in.as_ref();
        let said_in = said_in.map_or_else(String::new, |m| format!(" It was said in {m}."));
        let means = self.means.as_ref();
        let means = means.map_or_else(String::new, |m| {
            format!("Theseus takes it as: {}\n\n", prose(m))
        });
        format!(
            "---\ntype: Way\ntitle: {}\nstatus: draft\ngenerated: {{by: \"theseus\", at: \"{at}\"}}\ntheseus:\n  said: {}\n{}  when: {}\n{}  relations:\n    - {{rel: serves, to: {}}}\n---\n\n> {}\n\n{means}{holds}{said_in}\n",
            quoted(&title),
            quoted(&self.said),
            field("means", &self.means),
            quoted(&self.when),
            field("said_in", &self.said_in),
            quoted(&serves.relative_from(id)),
            prose(&self.said),
        )
    }
}

impl Concept {
    /// The rule on this page while work is held to it: the user picked it as it reads, and has
    /// not dropped it.
    pub fn in_force(&self) -> Option<&Way> {
        let theirs = self.verified.iter().any(|v| v.by.starts_with("human:"));
        let picked = theirs && self.status == Some(Status::Stable);
        self.way.as_ref().filter(|_| picked)
    }
}

impl Bundle {
    /// The rules in force, the one picked last first.
    pub fn ways(&self) -> Vec<(&Concept, &Way)> {
        let mut ways: Vec<_> = self
            .concepts()
            .filter_map(|c| Some((c, c.in_force()?)))
            .collect();
        let since = |c: &Concept| c.verified.iter().map(|v| v.at.clone()).max();
        ways.sort_by_key(|(c, _)| std::cmp::Reverse((since(c), number(&c.id))));
        ways
    }

    /// The path of a rule to come.
    pub fn next_way(&self) -> ConceptId {
        let mut paths = (1..).map(|n| format!("{DIR}/rule-{n}.md"));
        let free = paths.find(|path| !self.contains_file(path));
        ConceptId::new(&free.expect("some number is free")).expect("a path in the World")
    }
}

fn number(id: &ConceptId) -> Option<u32> {
    let digits = id.file_name().trim_end_matches(".md").rsplit('-').next();
    digits.and_then(|n| n.parse().ok())
}

/// Words as Markdown that reads as those words: what they say is never a link or a heading.
pub fn prose(words: &str) -> String {
    let mut out = String::new();
    for c in words.chars() {
        if "\\`*_[]()<>#|~&".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
