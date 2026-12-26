//! What the sovereign decided, by the record (`spec/Canon.tla`, `HeldTo`). A page is a file: a crew
//! with a shell, a colleague's commit or a project that was cloned can put any words there, a
//! signature included. So nothing is told as the sovereign's word because a page says so. It is
//! their word when the ledger has their decision, and it stays their word when somebody writes over
//! the page, until they decide something else.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use rusqlite::Connection;
use theseus_canon::{Bundle, Change, Concept, ConceptId, Way};
use theseus_ledger::{self as ledger, ProposalId, RulePick, Seen, content_hash, files};

use crate::machine::Genesis;
use crate::{Result, recall, ship};

struct Decision {
    proposal: ProposalId,
    /// `None`: they dropped the page.
    text: Option<String>,
    at: String,
}

/// The pages the sovereign decided, each as they last did.
#[derive(Default)]
pub struct Decisions {
    pages: BTreeMap<String, Decision>,
    /// The paths, the one decided last first.
    newest: Vec<String>,
    /// The card of the first goal, which no proposal has.
    first: Option<Genesis>,
}

impl Decisions {
    pub fn read(conn: &Connection) -> Result<Decisions> {
        let mut all = Decisions::default();
        for d in ledger::decided(conn)? {
            let change = Change::from_fields(|name| d.change[name].as_str());
            let text = match change {
                Ok(Change::Create { text, .. } | Change::Update { text, .. }) => Some(text),
                Ok(Change::Deprecate { .. }) | Err(_) => None,
            };
            let decision = Decision {
                proposal: d.proposal,
                text,
                at: d.at,
            };
            all.newest.push(d.page.clone());
            all.pages.insert(d.page, decision);
        }
        all.first = recall(conn);
        Ok(all)
    }

    /// `page` says what the sovereign decided, and nobody wrote over it since.
    pub fn stands_in(&self, page: &Concept) -> bool {
        match (self.pages.get(page.id.as_str()), &self.first) {
            (Some(d), _) => d.text.as_ref().is_some_and(|text| page.reads_as(text)),
            (None, Some(first)) => ship::agreed(first, page),
            (None, None) => false,
        }
    }
}

/// How the page of a rule reads now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stands {
    AsDecided,
    /// Somebody wrote over it. The rule it says now, if it says another one.
    Otherwise(Option<Way>),
    Gone,
}

/// A rule that work is held to: the sovereign picked it, in these words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRule {
    pub id: ConceptId,
    pub way: Way,
    /// The change that made it a rule, as it was written, and when they decided it.
    pub decided: ProposalId,
    pub text: String,
    pub at: String,
    pub page: Stands,
    /// What the page says besides the rule ([`Concept::besides`]).
    pub besides: String,
    /// The SHA-256 of the page as it is; empty when there is none.
    pub hash: String,
}

impl HeldRule {
    pub fn seen(&self) -> Seen {
        Seen {
            page: self.id.to_string(),
            hash: self.hash.clone(),
            decided: Some(self.decided),
        }
    }
}

/// A rule that a page says a person verified, and that nobody picked here. No work is held to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loose {
    pub id: ConceptId,
    pub way: Way,
    /// What the page says besides the rule ([`Concept::besides`]).
    pub besides: String,
    pub hash: String,
}

impl Loose {
    pub fn seen(&self) -> Seen {
        Seen {
            page: self.id.to_string(),
            hash: self.hash.clone(),
            decided: None,
        }
    }
}

/// Most rules in force at a time: every crew reads all of them before each piece of work.
const RULES: usize = 12;
/// What they may take up together, in characters.
const ALL_RULES: usize = 3_000;

/// A rule there is no room for. It says so to whoever picks: every way out is theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Full {
    /// As many are kept as there may be.
    Many(usize),
    /// It takes more characters than all of them may together.
    Long(usize),
    /// It would fit if some of the others, so many, were not kept.
    Beside(usize),
}

impl fmt::Display for Full {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let read = "Every crew reads all your rules before it starts";
        match self {
            Full::Many(n) => write!(
                f,
                "No more rules fit: you keep {n}. {read}. Drop one, and this one can be kept."
            ),
            Full::Long(n) => write!(
                f,
                "This rule is too long to keep: it takes {n} characters, and all your rules together may take {ALL_RULES}. {read}. Said in fewer words, it can be kept."
            ),
            Full::Beside(n) => {
                let others = match n {
                    1 => "the one you keep".to_owned(),
                    n => format!("the {n} you keep"),
                };
                write!(
                    f,
                    "This rule does not fit beside {others}: together they may take {ALL_RULES} characters. {read}. Drop one, or say this one in fewer words."
                )
            }
        }
    }
}

/// Whether `way` fits beside `others`.
pub fn room<'a>(
    others: impl IntoIterator<Item = &'a Way>,
    way: &Way,
) -> std::result::Result<(), Full> {
    let size = |w: &Way| w.line().chars().count() + w.when.chars().count();
    let (many, taken) = (others.into_iter()).fold((0, 0), |(n, taken), w| (n + 1, taken + size(w)));
    match size(way) {
        long if long > ALL_RULES => Err(Full::Long(long)),
        _ if many >= RULES => Err(Full::Many(many)),
        more if taken + more > ALL_RULES => Err(Full::Beside(many)),
        _ => Ok(()),
    }
}

/// The rules of a World, by the record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    /// The one picked last first.
    pub held: Vec<HeldRule>,
    pub loose: Vec<Loose>,
    /// Every page they ever decided: none of these paths is given to another rule.
    decided: BTreeSet<String>,
}

impl Rules {
    pub fn read(conn: &Connection, world: &Bundle) -> Result<Rules> {
        Ok(Rules::of(&Decisions::read(conn)?, world))
    }

    pub fn of(decisions: &Decisions, world: &Bundle) -> Rules {
        let held: Vec<HeldRule> = (decisions.newest.iter())
            .filter_map(|path| rule(path, &decisions.pages[path], world))
            .collect();
        let known = |w: &Way| held.iter().any(|h| same(&h.way, w));
        let loose = world.concepts().filter_map(|c| {
            let way = c.claims()?;
            let here = held.iter().any(|h| h.id == c.id);
            (!here && !known(way)).then(|| Loose {
                id: c.id.clone(),
                way: way.clone(),
                besides: c.besides(&[way]),
                hash: content_hash(c.text().as_bytes()),
            })
        });
        let loose = loose.collect();
        let decided = decisions.newest.iter().cloned().collect();
        Rules {
            held,
            loose,
            decided,
        }
    }

    /// The rule on page `id`.
    pub fn get(&self, id: &str) -> Option<&HeldRule> {
        self.held.iter().find(|h| h.id.as_str() == id)
    }

    /// Whether `way` fits on the page `id`, beside every other rule they keep.
    pub fn room(&self, id: &ConceptId, way: &Way) -> std::result::Result<(), Full> {
        let others = self.held.iter().filter(|h| h.id != *id);
        room(others.map(|h| &h.way), way)
    }

    /// The same for the rules `loose`, all picked at once and written down in this order.
    pub fn room_for(&self, loose: &[Loose]) -> Vec<std::result::Result<(), Full>> {
        let mut kept: Vec<&Way> = self.held.iter().map(|h| &h.way).collect();
        (loose.iter())
            .map(|l| {
                room(kept.iter().copied(), &l.way)?;
                kept.push(&l.way);
                Ok(())
            })
            .collect()
    }

    /// The path for a rule to come.
    pub fn next(&self, world: &Bundle) -> ConceptId {
        world.next_way(|path| self.decided.contains(path))
    }

    /// What the sovereign has not been asked yet, or not since the page changed: the rules nobody
    /// picked here, and those whose page reads otherwise than they decided. A page that a change they
    /// approved is being written to reads otherwise for a moment, and is not asked about.
    pub fn unasked(&self, conn: &Connection) -> Result<(Vec<&Loose>, Vec<&HeldRule>)> {
        let picks = ledger::rule_picks(conn)?;
        let left: Vec<&Seen> = (picks.iter())
            .filter(|p| p.pick == RulePick::Leave)
            .map(|p| &p.seen)
            .collect();
        let waiting = ledger::waiting(conn)?;
        let moving = |page: &str| waiting.iter().any(|p| p.unfinished() && p.target == page);
        let new = |seen: Seen| !left.contains(&&seen) && !moving(&seen.page);
        let loose = self.loose.iter().filter(|l| new(l.seen())).collect();
        let held = self.held.iter();
        let otherwise = held.filter(|h| h.page != Stands::AsDecided && new(h.seen()));
        Ok((loose, otherwise.collect()))
    }
}

/// The same rule, wherever it was said.
fn same(a: &Way, b: &Way) -> bool {
    (&a.said, &a.means, &a.when) == (&b.said, &b.means, &b.when)
}

fn rule(path: &str, decision: &Decision, world: &Bundle) -> Option<HeldRule> {
    let id = ConceptId::new(path).ok()?;
    let text = decision.text.clone()?;
    let way = Concept::parse(&id, &text)?.way?;
    let now = world.read(path);
    let besides = now.map_or_else(String::new, |c| {
        let says = c.way.as_ref().into_iter();
        c.besides(&says.chain([&way]).collect::<Vec<_>>())
    });
    let page = match now {
        Some(c) if c.reads_as(&text) => Stands::AsDecided,
        Some(c) => Stands::Otherwise(c.claims().filter(|w| !same(w, &way)).cloned()),
        None if world.contains_file(path) => Stands::Otherwise(None),
        None => Stands::Gone,
    };
    // a page that cannot be read is told by the file itself
    let bytes = match page {
        Stands::Gone => None,
        _ => files::read(world.root().join(path)).ok(),
    };
    Some(HeldRule {
        id,
        way,
        decided: decision.proposal,
        text,
        at: decision.at.clone(),
        hash: bytes.map_or_else(String::new, |b| content_hash(&b)),
        page,
        besides,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(chars: usize) -> Way {
        Way {
            said: "x".repeat(chars),
            means: None,
            when: String::new(),
            said_in: None,
        }
    }

    #[test]
    fn what_does_not_fit_says_why_and_what_would() {
        let some = |n: usize, chars| vec![way(chars); n];
        assert_eq!(room(&some(11, 100), &way(100)), Ok(()));
        assert_eq!(room(&some(12, 1), &way(1)), Err(Full::Many(12)));
        assert_eq!(room(&some(2, 1000), &way(900)), Ok(()));
        assert_eq!(room(&some(2, 1000), &way(1100)), Err(Full::Beside(2)));
        assert!(matches!(room(&[], &way(3001)), Err(Full::Long(_))));
        let says = |full: Full| full.to_string();
        assert!(says(Full::Long(3001)).contains("Said in fewer words"));
        assert!(says(Full::Beside(2)).contains("beside the 2 you keep"));
        assert!(says(Full::Many(12)).contains("you keep 12"));
    }
}
