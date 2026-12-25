//! Rules the user keeps: how work is to be done from now on, in their own words. Each is a page of
//! the core type `Way`, written by the host from what they said and picked, never by a model. The
//! fields under `theseus:` are the rule; the body shows the same to whoever reads the page.

use serde_json::Value;

use crate::bundle::{Bundle, Concept, Status};
use crate::canon::Front;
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
        format!(
            "---\ntype: Way\ntitle: {}\nstatus: draft\ngenerated: {{by: \"theseus\", at: \"{at}\"}}\ntheseus:\n  said: {}\n{}  when: {}\n{}  relations:\n    - {{rel: serves, to: {}}}\n---\n\n{}",
            quoted(&title),
            quoted(&self.said),
            field("means", &self.means),
            quoted(&self.when),
            field("said_in", &self.said_in),
            quoted(&serves.relative_from(id)),
            self.body(),
        )
    }

    /// The same for whoever reads the page.
    fn body(&self) -> String {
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
        format!("> {}\n\n{means}{holds}{said_in}\n", prose(&self.said))
    }
}

impl Concept {
    /// The rule this page says a person verified. Anybody who can write a file can write that, so
    /// it holds no work to anything: only the record of a pick does (Canon.tla `HeldTo`).
    pub fn claims(&self) -> Option<&Way> {
        let signed = self.verified.iter().any(|v| v.by.starts_with("human:"));
        let claims = signed && self.status == Some(Status::Stable);
        self.way.as_ref().filter(|_| claims)
    }

    /// What the page says besides the rule: what somebody wrote under it, such as why they want it.
    /// `rules`: whatever the host may have written there as the rule itself.
    pub fn besides(&self, rules: &[&Way]) -> String {
        let ours: Vec<String> = rules.iter().map(|w| w.body()).collect();
        let ours: Vec<&str> = (ours.iter().flat_map(|body| body.lines()))
            .filter(|l| !l.is_empty())
            .collect();
        let rest = self
            .body()
            .lines()
            .filter(|l| !ours.contains(&l.trim_end()));
        let rest: Vec<&str> = rest.collect();
        rest.join("\n").trim_matches('\n').to_owned()
    }

    /// It reads as `decided`, apart from what a verification changes.
    pub fn reads_as(&self, decided: &str) -> bool {
        unverified(self.text()) == unverified(decided)
    }
}

/// The lines of a page, without what a verification writes into it.
fn unverified(text: &str) -> Vec<String> {
    let mut front = Front::new(text);
    front.set("verified", Vec::new(), None);
    let status = front.field("status").map(|r| front.lines[r].to_vec());
    let live = ["status: draft", "status: stable"];
    if status.is_some_and(|l| l.len() == 1 && live.contains(&l[0].trim_end())) {
        front.set("status", Vec::new(), None);
    }
    front.lines
}

impl Bundle {
    /// The path of a rule to come: one that no file has, nor any rule that was ever picked.
    pub fn next_way(&self, picked: impl Fn(&str) -> bool) -> ConceptId {
        let mut paths = (1..).map(|n| format!("{DIR}/rule-{n}.md"));
        let free = paths.find(|path| !self.contains_file(path) && !picked(path));
        ConceptId::new(&free.expect("some number is free")).expect("a path in the World")
    }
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
