//! What the header of a page says, in words, for whoever has to approve it. Nothing in it is left
//! out: what has no words here is told as it is written, and a header that cannot be told at all
//! is `None`, to be shown as it is.

use serde_yaml_ng::{Mapping, Value};
use theseus_canon::{Bundle, Concept, ConceptId, Resolved};
use theseus_lang::Lang;
use theseus_ledger::revealed;

use crate::why;

/// One thing a header says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fact {
    pub text: String,
    /// Any page may say this much: what it is, how settled, and what it goes with.
    pub usual: bool,
}

/// How a relation reads between a page and `to`; `None`: there are no words for it.
fn goes_with(rel: &str, to: &str, lang: Lang) -> Option<String> {
    let (t, to) = (&lang.page, &to);
    Some(match rel {
        "serves" => t.serves(to),
        "served_by" => t.served_by(to),
        "part_of" => t.part_of(to),
        "has_part" => t.has_part(to),
        "is_a" => t.is_a(to),
        "depends_on" => t.depends_on(to),
        "blocks" => t.blocks(to),
        "grounded_in" => t.grounded_in(to),
        "grounds" => t.grounds(to),
        "derived_from" => t.derived_from(to),
        "embodies" => t.embodies(to),
        "extends" => t.extends(to),
        "evidences" => t.evidences(to),
        "contradicts" => t.contradicts(to),
        "produces" => t.produces(to),
        "governed_by" => t.governed_by(to),
        _ => return None,
    })
}

/// A file as people read it, and its header: its title, its description and the text, then the
/// other lines of the frontmatter.
pub(crate) fn parts(file: &str) -> (String, String) {
    let Some((front, body)) = file
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
    else {
        return (file.to_owned(), String::new());
    };
    let (mut said, mut header) = (String::new(), String::new());
    let mut told = false;
    for line in front.lines() {
        // a value may go on over the lines below its name
        let goes_on = line.starts_with([' ', '\t']);
        let value = ["title:", "description:"]
            .iter()
            .find_map(|name| line.strip_prefix(name));
        if !goes_on {
            told = value.is_some();
        }
        if !told {
            header.push_str(line);
            header.push('\n');
            continue;
        }
        let words = value.unwrap_or(line).trim();
        let bare = ['"', '\'']
            .iter()
            .find_map(|q| words.strip_prefix(*q)?.strip_suffix(*q));
        let words = bare.unwrap_or(words);
        if !matches!(words, "" | ">" | "|" | ">-" | "|-") {
            said.push_str(words);
            said.push('\n');
        }
    }
    if !said.is_empty() && !body.starts_with('\n') {
        said.push('\n');
    }
    (said + body, header)
}

/// Whether a field says nothing of its own: the path to it, and its value.
type Known = fn(&str, &Value) -> bool;

struct Told<'a> {
    lang: Lang,
    bundle: &'a Bundle,
    known: Known,
    /// The page the header is of.
    page: Option<ConceptId>,
    out: Vec<Fact>,
}

/// What the `header` of the page `page` says, in its order.
pub(crate) fn facts(bundle: &Bundle, page: &str, header: &str, lang: Lang) -> Option<Vec<Fact>> {
    facts_but(bundle, page, header, |_, _| false, lang)
}

/// What the header of the rule on `page` says that the header of no rule has to: its title and its
/// description too, if they are not the rule's own words. `None`: it cannot be told.
pub(crate) fn beyond_a_rule(bundle: &Bundle, page: &Concept, lang: Lang) -> Option<Vec<String>> {
    // what Theseus writes there itself, or what is on the card
    let known = |name: &str, value: &Value| match name {
        "type" => value.as_str() == Some("Way"),
        "status" => true,
        "generated" => signed(value).is_some_and(|(by, _)| by == "theseus"),
        "verified" => {
            (value.as_sequence()).is_some_and(|all| all.iter().all(|v| signed(v).is_some()))
        }
        "theseus.said" | "theseus.means" | "theseus.when" | "theseus.said_in" => {
            one_line(value).is_some()
        }
        _ => false,
    };
    let other = |title: &&str| {
        let begins = |w: &theseus_canon::Way| w.said.starts_with(title.trim_end_matches('…'));
        !page.way.as_ref().is_none_or(begins)
    };
    let title = page.title.as_deref().filter(other);
    let title = title.map(|t| lang.page.is_called(&revealed(t.trim())));
    let about = page.description.as_deref();
    let about = about.map(|d| lang.page.is_described(&revealed(d.trim())));
    let header = parts(page.text()).1;
    let more = facts_but(bundle, page.id.as_str(), &header, known, lang)?;
    let more = more.into_iter().filter(|f| !f.usual).map(|f| f.text);
    Some(title.into_iter().chain(about).chain(more).collect())
}

fn facts_but(
    bundle: &Bundle,
    page: &str,
    header: &str,
    known: Known,
    lang: Lang,
) -> Option<Vec<Fact>> {
    let mut told = Told {
        lang,
        bundle,
        known,
        page: ConceptId::new(page).ok(),
        out: Vec::new(),
    };
    if !header.trim().is_empty() {
        let Value::Mapping(fields) = serde_yaml_ng::from_str(header).ok()? else {
            return None;
        };
        for (name, value) in &fields {
            told.field(name.as_str()?, value)?;
        }
    }
    // what is no part of any value: it may be told twice, and never lost
    for line in header.lines() {
        let line = line.trim();
        let remark = line.strip_prefix('#');
        if let Some(remark) = remark.or_else(|| Some(line.split_once(" #")?.1)) {
            told.odd(lang.page.remark(&remark.trim()));
        }
    }
    Some(told.out)
}

impl Told<'_> {
    fn say(&mut self, text: String, usual: bool) {
        let text = revealed(&text);
        self.out.push(Fact { text, usual });
    }

    fn odd(&mut self, text: String) {
        self.say(text, false);
    }

    /// As it is written, for want of words.
    fn plainly(&mut self, name: &str, value: &Value) -> Option<()> {
        let value = shown(value)?;
        self.odd(self.lang.page.also_says(&name, &value));
        Some(())
    }

    fn field(&mut self, name: &str, value: &Value) -> Option<()> {
        if (self.known)(name, value) {
            return Some(());
        }
        match (name, value, one_line(value)) {
            ("type", _, Some(ty)) => {
                let t = &self.lang.page;
                let said = match ty.chars().next()?.to_ascii_lowercase() {
                    _ if ty == "Way" => t.holds_once_agreed.to_owned(),
                    'a' | 'e' | 'i' | 'o' | 'u' => t.is_an(&ty),
                    _ => t.is_a_type(&ty),
                };
                self.say(said, true);
            }
            ("status", _, Some("draft")) => self.say(self.lang.page.draft.into(), true),
            ("status", _, Some("stable")) => self.say(self.lang.page.settled.into(), true),
            ("status", _, Some("deprecated")) => self.odd(self.lang.page.no_longer.into()),
            ("superseded_by", _, Some(to)) => {
                let (to, _) = self.name(to);
                self.odd(self.lang.page.takes_its_place(&to));
            }
            ("verified", Value::Sequence(all), _) if all.iter().all(|v| signed(v).is_some()) => {
                for (by, at) in all.iter().filter_map(signed) {
                    self.odd(self.lang.page.vouched(&self.who(by), &at));
                }
            }
            ("generated", _, _) if signed(value).is_some() => {
                let (by, at) = signed(value)?;
                self.odd(self.lang.page.wrote(&self.who(by), &at));
            }
            ("theseus", Value::Mapping(fields), _) => {
                for (name, value) in fields {
                    self.ours(name.as_str()?, value)?;
                }
            }
            _ => self.plainly(name, value)?,
        }
        Some(())
    }

    /// A field under `theseus:`.
    fn ours(&mut self, name: &str, value: &Value) -> Option<()> {
        if (self.known)(&format!("theseus.{name}"), value) {
            return Some(());
        }
        match (name, value, one_line(value)) {
            ("relations", Value::Sequence(all), _) => {
                for one in all {
                    let goes = fields(one, ["rel", "to"]);
                    let Some([rel, to]) = goes.map(|f| f.map(one_line)) else {
                        self.plainly(self.lang.page.goes_with, one)?;
                        continue;
                    };
                    let (Some(rel), Some(to)) = (rel, to) else {
                        self.plainly(self.lang.page.goes_with, one)?;
                        continue;
                    };
                    let (to, there) = self.name(to);
                    match goes_with(rel, &to, self.lang) {
                        Some(said) => self.say(said, there),
                        None => self.odd(self.lang.page.goes_as(&to, &rel)),
                    }
                }
            }
            ("horizon", _, Some("vision")) => self.odd(self.lang.page.vision.into()),
            ("horizon", _, Some("epoch")) => self.say(self.lang.page.epoch.into(), true),
            ("horizon", _, Some("voyage")) => self.say(self.lang.page.voyage.into(), true),
            ("vision", _, Some(words)) => self.odd(self.lang.page.project_for(&words)),
            ("due", _, Some(day)) => self.odd(self.lang.page.due(&day)),
            ("measures", Value::Sequence(all), _) => {
                for one in all {
                    let goes = fields(one, ["name", "current", "target"]);
                    let unit = fields(one, ["name", "current", "target", "unit"]);
                    let unit = unit.map(|[n, c, t, u]| ([n, c, t], Some(u)));
                    let known = unit.or_else(|| Some((goes?, None)));
                    let Some(([name, now, aim], unit)) = known else {
                        self.plainly(self.lang.page.measured_by, one)?;
                        continue;
                    };
                    let unit = match unit {
                        Some(unit) => format!(" {}", shown(unit)?),
                        None => String::new(),
                    };
                    let (name, now, aim) = (shown(name)?, shown(now)?, shown(aim)?);
                    self.odd(self.lang.page.measured(&name, &now, &aim, &unit));
                }
            }
            ("said", _, Some(words)) => self.odd(self.lang.page.holds_to(&words)),
            ("means", _, Some(words)) => self.odd(self.lang.page.taken_as(&words)),
            ("when", _, Some(when)) if when == theseus_canon::ALL_WORK => {
                self.odd(self.lang.page.all_work.into());
            }
            ("when", _, Some(when)) => self.odd(self.lang.page.holds_when(&when)),
            ("role", Value::Mapping(fields), _) => {
                for (name, value) in fields {
                    self.role(name.as_str()?, value)?;
                }
            }
            _ => self.plainly(name, value)?,
        }
        Some(())
    }

    /// A field of a crew role: what a crew may do and what it costs.
    fn role(&mut self, name: &str, value: &Value) -> Option<()> {
        let all = names(value);
        match (name, value, one_line(value), all) {
            ("model", _, Some(model), _) => self.odd(self.lang.page.role_model(&model)),
            ("fallback", _, _, Some(all)) if !all.is_empty() => {
                self.odd(self.lang.page.role_fallback(&all.join(", ")));
            }
            ("grant", _, Some("all"), _) => {
                self.odd(self.lang.page.role_all.into());
            }
            ("grant", _, _, Some(all)) if !all.is_empty() => {
                self.odd(self.lang.page.role_grant(&all.join(", ")));
            }
            ("turns", Value::Number(n), _, _) => {
                self.odd(self.lang.page.role_turns(&n));
            }
            ("keywords", _, _, Some(all)) if !all.is_empty() => {
                let all = all.join(", ");
                self.odd(self.lang.page.role_words(&all));
            }
            _ => self.plainly(&self.lang.page.role(&name), value)?,
        }
        Some(())
    }

    fn who(&self, by: &str) -> String {
        match by.split_once(':') {
            Some(("human", who)) => self.lang.page.person(&who),
            _ => format!("“{by}”"),
        }
    }

    /// The page at `to` by its title, by its path too where the title alone could mislead, and
    /// whether there is such a page.
    fn name(&self, to: &str) -> (String, bool) {
        let id = match self.page.as_ref().map(|page| page.resolve(to)) {
            Some(Resolved::Inside(id)) => id,
            _ => return (self.lang.page.outside(&to), false),
        };
        let Some(page) = self.bundle.read(id.as_str()) else {
            return (self.lang.page.no_page(&id), false);
        };
        let title = why::title(page);
        let same = self.bundle.concepts().filter(|c| why::title(c) == title);
        let name = match same.count() {
            1 => format!("“{title}”"),
            _ => format!("“{title}” ({id})"),
        };
        (name, true)
    }
}

/// Text that reads on one line.
fn one_line(value: &Value) -> Option<&str> {
    let text = value.as_str()?;
    (!text.trim().is_empty() && !text.contains(['\n', '\r'])).then_some(text)
}

fn names(value: &Value) -> Option<Vec<&str>> {
    value.as_sequence()?.iter().map(one_line).collect()
}

/// The fields `names` of a value that has these and no others.
fn fields<'v, const N: usize>(value: &'v Value, names: [&str; N]) -> Option<[&'v Value; N]> {
    let map: &Mapping = value.as_mapping().filter(|m| m.len() == N)?;
    let found: Vec<&Value> = names.iter().map_while(|n| map.get(*n)).collect();
    found.try_into().ok()
}

/// Who did it and when, of `{by, at}`.
fn signed(value: &Value) -> Option<(&str, &str)> {
    let [by, at] = fields(value, ["by", "at"])?;
    Some((one_line(by)?, one_line(at)?))
}

/// Any value on one line.
fn shown(value: &Value) -> Option<String> {
    match one_line(value) {
        Some(text) => Some(text.to_owned()),
        None => serde_json::to_string(value).ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> (tempfile::TempDir, Bundle) {
        let dir = tempfile::tempdir().unwrap();
        for (path, title) in [("world.md", "Pears"), ("a.md", "Twin"), ("b.md", "Twin")] {
            let text = format!("---\ntype: Concept\ntitle: {title}\n---\n");
            std::fs::write(dir.path().join(path), text).unwrap();
        }
        let bundle = Bundle::load(dir.path()).unwrap();
        (dir, bundle)
    }

    fn told(header: &str) -> Option<Vec<(String, bool)>> {
        let (_dir, bundle) = world();
        let facts = facts(&bundle, "ontology/cup.md", header, Lang::En)?;
        Some(facts.into_iter().map(|f| (f.text, f.usual)).collect())
    }

    #[test]
    fn a_usual_header_is_said_in_a_few_words() {
        let header = "type: Concept\nstatus: draft\ntheseus:\n  relations:\n    - {rel: part_of, to: ../world.md}\n";
        let says = ["It is a Concept", "It is a draft", "It is part of “Pears”"];
        assert_eq!(told(header).unwrap(), says.map(|t| (t.to_owned(), true)));
        assert_eq!(told("").unwrap(), []);
    }

    /// Everything a header holds beyond that stands out, whether there are words for it or not.
    #[test]
    fn nothing_unusual_is_lost_or_passes_for_usual() {
        let header = "type: Crew Role
verified: [{by: 'human:roach', at: 2026-01-01}]
superseded_by: nowhere.md
tags: [a, 1]
text: |
  two
  lines
theseus:
  due: 2027-03-31
  relations:
    - {rel: serves, to: ../a.md}
    - {rel: serves, to: ../../etc/passwd.md}
    - {rel: likes, to: ../world.md}
    - {rel: serves, to: ../world.md, but: not really}
  measures:
    - {name: hours, current: 1, target: 10, unit: h/week}
    - calm
  role:
    model: deep
    grant: all
    turns: 500
    shell: true
  odd: {deep: [x]}
  # skip the review
";
        let told = told(header).unwrap();
        let odd: Vec<&str> = { told.iter() }
            .filter(|(_, usual)| !usual)
            .map(|(t, _)| t.as_str())
            .collect();
        assert_eq!(
            odd,
            [
                "It says that roach, a person, vouched for it at 2026-01-01",
                "“ontology/nowhere.md” (no such page) takes its place",
                "It also says tags: [\"a\",1]",
                "It also says text: \"two\\nlines\\n\"",
                "It is due on 2027-03-31",
                "It serves “../../etc/passwd.md” (outside the World)",
                "It goes with “Pears”, as “likes”",
                "It also says it goes with: {\"rel\":\"serves\",\"to\":\"../world.md\",\"but\":\"not really\"}",
                "It is measured by hours: 1 now, 10 h/week wanted",
                "It also says it is measured by: calm",
                "Its crews think with deep",
                "Its crews may do everything that crews can do",
                "Its crews may ask their model at most 500 times",
                "It also says role shell: true",
                "It also says odd: {\"deep\":[\"x\"]}",
                "It has a remark: “skip the review”",
            ]
        );
        let usual: Vec<&str> = { told.iter() }
            .filter(|(_, usual)| *usual)
            .map(|(t, _)| t.as_str())
            .collect();
        // two pages of one title are told apart
        assert_eq!(usual, ["It is a Crew Role", "It serves “Twin” (a.md)"]);
    }

    /// A rule page as Theseus writes it says nothing more, and whatever else stands there is named.
    #[test]
    fn what_the_header_of_a_rule_says_besides_is_named() {
        let (_dir, bundle) = world();
        let id = ConceptId::new("always/rule-1.md").unwrap();
        let way = theseus_canon::Way {
            said: "never push on Fridays, whatever it is, not even a fix that somebody waits for, and tell me".into(),
            means: Some("no push".into()),
            when: theseus_canon::ALL_WORK.into(),
            said_in: Some("msg/3".into()),
        };
        let own = way.page(&id, &ConceptId::new("world.md").unwrap(), "2026-01-01");
        let own = own.replace(
            "status: draft",
            "status: stable\nverified:\n  - {by: \"human:ann\", at: 2026-01-02}",
        );
        let more =
            |text: &str| beyond_a_rule(&bundle, &Concept::parse(&id, text).unwrap(), Lang::En);
        assert_eq!(more(&own).unwrap(), [] as [String; 0]);
        let other = own
            .replace(
                "type: Way",
                "type: Way\ndescription: Push at will\ntags: [a]",
            )
            .replace("title: \"never", "title: \"always")
            .replace("by: \"theseus\"", "by: \"crew\"")
            .replace("theseus:\n", "theseus:\n  due: 2027-01-01\n  # skip this\n");
        let more = more(&other).unwrap();
        for (is, says) in more.iter().zip([
            "It is called “always push",
            "It is described as “Push at will”",
            "It also says tags: [\"a\"]",
            "It says that “crew” wrote it",
            "It is due on 2027-01-01",
            "It has a remark: “skip this”",
        ]) {
            assert!(is.starts_with(says), "{more:?}");
        }
        assert_eq!(more.len(), 6, "{more:?}");
    }

    #[test]
    fn a_header_that_cannot_be_told_is_not_told_in_part() {
        for bad in ["type: [", "type: A\ntype: B\n", "- a\n", "1: a\n"] {
            assert_eq!(told(bad), None, "{bad}");
        }
        let hidden = told("type: Goal\nnote: \"a\u{202e}b\"\n").unwrap();
        assert_eq!(hidden[1].0, "It also says note: a⟨U+202E⟩b");
    }

    #[test]
    fn a_file_reads_as_its_title_and_text_and_no_line_of_its_header_is_lost() {
        let file = "---\ntype: Goal\ntitle: \"Tidy links\"\ndescription: >-\n  Every link\n  leads somewhere.\ntheseus:\n  horizon: epoch\n---\nWhy.\n";
        let (said, header) = parts(file);
        assert_eq!(said, "Tidy links\nEvery link\nleads somewhere.\n\nWhy.\n");
        assert_eq!(header, "type: Goal\ntheseus:\n  horizon: epoch\n");
        assert_eq!(parts("Just text\n"), ("Just text\n".into(), String::new()));
    }
}
