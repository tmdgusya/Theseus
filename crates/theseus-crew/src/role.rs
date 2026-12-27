//! The crew table: roles as data. Each built-in role is a markdown doc in `roles/`, the same shape
//! as a World's `crew/<role>.md`, which overrides the fields it sets or adds a role of its own.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use theseus_host::canon::Bundle;
use theseus_host::ledger::{Task, content_hash};
use theseus_host::{Grant, bridge, host_functions};
use theseus_lang::{Lang, Phrase};

use crate::Failure;

/// Every role has these, whatever its doc says: it can read its Task and what its own scripts gave
/// back, keep the logbook, see its budget, and end by reporting (charter articles 2, 4, 5 and 6).
pub const UNIVERSAL: [&str; 6] = [
    "thread.task",
    theseus_host::record::READ,
    "log.write",
    "log.correct",
    "budget.remaining",
    "report",
];

/// Every role of a crew has these too, and [`VOICE`] does not: what its work came from is the talk
/// it is in.
pub const CREWS: [&str; 1] = [theseus_host::talk::READ];

/// The role a Task gets when it names none and no keyword matches.
pub const DEFAULT_ROLE: &str = "shipwright";

/// The role that answers the sovereign in a conversation ([`crate::talk`]).
pub const VOICE: &str = "theseus";

/// What [`VOICE`] may never be granted: a conversation does no work, and waits on no petition
/// that would hold up every message after it.
const NOT_IN_TALK: [&str; 5] = ["sh", "fs.write", "fs.edit", "memo.set", "petition.ask"];

/// Names no World may give a role: the sovereign's signature, and the dispatcher's own gates.
const RESERVED: [&str; 2] = ["captain", "dispatcher"];

const BUILTIN: [(&str, &str); 9] = [
    ("auditor", include_str!("../roles/auditor.md")),
    ("cartographer", include_str!("../roles/cartographer.md")),
    ("crew", include_str!("../roles/crew.md")),
    ("herald", include_str!("../roles/herald.md")),
    ("logician", include_str!("../roles/logician.md")),
    ("navigator", include_str!("../roles/navigator.md")),
    ("scout", include_str!("../roles/scout.md")),
    ("shipwright", include_str!("../roles/shipwright.md")),
    (VOICE, include_str!("../roles/theseus.md")),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Role {
    pub name: String,
    pub title: String,
    /// One line: what the role does.
    pub summary: String,
    /// The role's part of the system prompt.
    pub prompt: String,
    /// The model the role asks for first: a catalog alias, `provider/id`, or `mock:<file>`.
    pub model: String,
    /// The models to retry on, in order, when the one before fails at the provider.
    pub fallback: Vec<String>,
    /// The host functions bound for the role, [`UNIVERSAL`] and [`CREWS`] included.
    #[serde(serialize_with = "grant_names")]
    pub grant: Grant,
    /// The most model requests a run of this role may make, if a World doc says so.
    pub turns: Option<u32>,
    /// Title words that send an unassigned Task to this role.
    pub keywords: Vec<String>,
    /// Its runs must use a provider other than the runs whose work it reviews (charter
    /// article 4); a dispatch that cannot find one holds the Task instead.
    pub independent: bool,
    /// Where the definition comes from: `built-in`, then any World doc that changed it.
    #[serde(skip)]
    pub source: Vec<String>,
    /// `summary` is a World's words, not those the role was built with.
    #[serde(skip)]
    pub described: bool,
}

/// What a built-in role does, as its doc has it in English.
fn built_in(name: &str, lang: Lang) -> Option<&'static str> {
    let t = &lang.role;
    Some(match name {
        "auditor" => t.auditor,
        "cartographer" => t.cartographer,
        "crew" => t.crew,
        "herald" => t.herald,
        "logician" => t.logician,
        "navigator" => t.navigator,
        "scout" => t.scout,
        "shipwright" => t.shipwright,
        VOICE => t.theseus,
        _ => return None,
    })
}

fn grant_names<S: serde::Serializer>(grant: &Grant, s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(grant.functions())
}

impl Role {
    /// The models to try, in order.
    pub fn chain(&self) -> Vec<String> {
        std::iter::once(self.model.clone())
            .chain(self.fallback.iter().cloned())
            .collect()
    }

    /// What it does, for the user: a World's own words, or those of a built-in role.
    pub fn does(&self, lang: Lang) -> &str {
        match built_in(&self.name, lang) {
            Some(said) if !self.described => said,
            _ => &self.summary,
        }
    }

    /// What it may do, for the user.
    pub fn may_said(&self, lang: Lang) -> String {
        self.abilities(lang, lang.role.ask_you)
    }

    /// The same for a model, which knows the user as `person`.
    pub fn may(&self, person: &str) -> String {
        self.abilities(Lang::En, &Lang::En.role.ask(&person))
    }

    fn abilities(&self, lang: Lang, ask: &str) -> String {
        let t = &lang.role;
        let grant = self.grant.functions();
        let all: [(&[&str], &str); 6] = [
            (&["fs.read", "fs.list"], t.read),
            (&["fs.write", "fs.edit"], t.change),
            (&["sh"], t.run),
            (&["canon.propose"], t.suggest),
            (&["thread.propose"], t.offer),
            (&["petition.ask"], ask),
        ];
        let can = all
            .iter()
            .filter(|(any, _)| any.iter().any(|f| grant.contains(f)));
        let can: Vec<&str> = can.map(|(_, what)| *what).collect();
        match can.is_empty() {
            true => t.only_reads.into(),
            false => can.join(", "),
        }
    }

    /// It plans work and does none itself: it may offer Tasks, and cannot change a file or run a
    /// command. The card of its work says that it starts what it plans.
    pub fn plans(&self) -> bool {
        let grant = self.grant.functions();
        let does = ["fs.write", "fs.edit", "sh"];
        grant.contains(&"thread.propose") && !does.iter().any(|f| grant.contains(f))
    }

    /// The `role-spec` plank: a hash of everything that shapes the role's runs.
    pub fn digest(&self) -> String {
        let text = serde_json::to_string(self).expect("a role serializes");
        content_hash(text.as_bytes())[..16].to_owned()
    }
}

/// The fields a role doc may set, under `theseus.role` in its frontmatter.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    model: Option<String>,
    fallback: Option<Vec<String>>,
    grant: Option<GrantField>,
    turns: Option<u32>,
    keywords: Option<Vec<String>>,
    independent: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum GrantField {
    /// `all`
    Word(String),
    List(Vec<String>),
}

#[derive(Debug, Default, Deserialize)]
struct Frontmatter {
    title: Option<String>,
    description: Option<String>,
    #[serde(default)]
    theseus: TheseusFields,
}

#[derive(Debug, Default, Deserialize)]
struct TheseusFields {
    role: Option<Fields>,
}

/// A role doc read: frontmatter and body.
struct Doc {
    front: Frontmatter,
    body: String,
}

fn parse(text: &str) -> Result<Doc, Phrase> {
    let rest = text
        .strip_prefix("---\n")
        .ok_or_else(|| Phrase::of(|l| l.crew.no_frontmatter))?;
    let (yaml, body) = match rest.find("\n---\n") {
        Some(at) => (&rest[..at], &rest[at + 5..]),
        None => (
            rest.strip_suffix("\n---")
                .ok_or_else(|| Phrase::of(|l| l.crew.never_closes))?,
            "",
        ),
    };
    let front: Frontmatter =
        serde_yaml_ng::from_str(yaml).map_err(|e| Phrase::of(|l| l.crew.frontmatter(&e)))?;
    Ok(Doc {
        front,
        body: body.trim().to_owned(),
    })
}

/// The grant of the role `name`.
fn grant(name: &str, field: GrantField) -> Result<Grant, Phrase> {
    match field {
        GrantField::Word(w) if w == "all" => Ok(Grant::All),
        GrantField::Word(w) => Err(Phrase::of(|l| l.crew.grant_is(&format!("{w:?}")))),
        GrantField::List(names) => {
            let known: BTreeSet<&str> = host_functions().collect();
            if let Some(unknown) = names.iter().find(|n| !known.contains(n.as_str())) {
                return Err(Phrase::of(|l| l.crew.grant_names(&unknown)));
            }
            Ok(Grant::only(
                names
                    .iter()
                    .map(String::as_str)
                    .chain(UNIVERSAL)
                    .chain(CREWS.into_iter().filter(|_| name != VOICE))
                    .collect::<Vec<_>>(),
            ))
        }
    }
}

impl Role {
    /// A role from a doc alone: a built-in, or a World role with no built-in of its name.
    fn new(name: &str, source: &str, doc: Doc) -> Result<Role, Phrase> {
        let fields = doc.front.theseus.role.unwrap_or_default();
        let missing = |field: &str| Phrase::of(|l| l.crew.needs(&field));
        if doc.body.is_empty() {
            return Err(Phrase::of(|l| l.crew.needs_prompt));
        }
        Ok(Role {
            name: name.to_owned(),
            title: doc.front.title.unwrap_or_else(|| name.to_owned()),
            summary: doc.front.description.unwrap_or_default(),
            prompt: doc.body,
            model: fields.model.ok_or_else(|| missing("theseus.role.model"))?,
            fallback: fields.fallback.unwrap_or_default(),
            grant: grant(
                name,
                fields.grant.ok_or_else(|| missing("theseus.role.grant"))?,
            )?,
            turns: fields.turns,
            keywords: fields.keywords.unwrap_or_default(),
            independent: fields.independent.unwrap_or(false),
            source: vec![source.to_owned()],
            described: false,
        })
    }

    /// This role with what a World doc sets laid over it.
    fn overlay(mut self, source: &str, doc: Doc) -> Result<Role, Phrase> {
        let fields = doc.front.theseus.role.unwrap_or_default();
        if let Some(title) = doc.front.title {
            self.title = title;
        }
        if let Some(summary) = doc.front.description {
            self.summary = summary;
            self.described = true;
        }
        if !doc.body.is_empty() {
            self.prompt = doc.body;
        }
        if let Some(model) = fields.model {
            self.model = model;
        }
        if let Some(fallback) = fields.fallback {
            self.fallback = fallback;
        }
        if let Some(g) = fields.grant {
            self.grant = grant(&self.name, g)?;
        }
        if fields.turns.is_some() {
            self.turns = fields.turns;
        }
        if let Some(keywords) = fields.keywords {
            self.keywords = keywords;
        }
        if let Some(independent) = fields.independent {
            self.independent = independent;
        }
        self.source.push(source.to_owned());
        Ok(self)
    }
}

/// How the dispatcher chose a Task's role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// The Task named it.
    Task,
    /// A keyword of the role is a word of the Task's title.
    Keyword(String),
    /// Nothing else applied: [`DEFAULT_ROLE`].
    Default,
}

impl Rule {
    /// As the ledger records it.
    pub fn as_record(&self) -> String {
        match self {
            Rule::Task => "task".into(),
            Rule::Keyword(word) => format!("keyword:{word}"),
            Rule::Default => "default".into(),
        }
    }

    /// In words, for people.
    pub fn describe(record: &str) -> String {
        match record.split_once(':') {
            Some(("keyword", word)) => format!("the title says {word:?}"),
            _ if record == "task" => "the Task named it".into(),
            _ if record == "default" => {
                format!("no role named or matched; {DEFAULT_ROLE} by default")
            }
            _ => record.to_owned(),
        }
    }
}

/// The roles a World's runs can take, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crew {
    roles: BTreeMap<String, Role>,
    /// The World's role docs that are left out, and why.
    problems: Vec<(String, Phrase)>,
}

impl Crew {
    /// The built-in roles alone.
    pub fn builtin() -> Crew {
        let roles = BUILTIN
            .iter()
            .map(|(name, text)| {
                let source = "built-in".to_owned();
                let role = parse(text)
                    .and_then(|doc| Role::new(name, &source, doc))
                    .expect("built-in role docs are valid");
                (name.to_string(), role)
            })
            .collect();
        Crew {
            roles,
            problems: Vec::new(),
        }
    }

    /// The built-in roles, changed and added to by the World's `crew/*.md` docs of type
    /// `Crew Role`. A doc that is wrong is left out, so a built-in role stays as it is and a new
    /// one is not there; [`Crew::problems`] names each.
    pub fn load(world: Option<&Bundle>) -> Crew {
        let mut crew = Crew::builtin();
        let Some(bundle) = world else {
            return crew;
        };
        for concept in bundle.concepts().filter(|c| c.is_type("Crew Role")) {
            let id = concept.id.as_str();
            let Some(name) = id
                .strip_prefix("crew/")
                .and_then(|n| n.strip_suffix(".md"))
                .filter(|n| !n.contains('/'))
            else {
                continue;
            };
            match crew.read(name, id, concept.text()) {
                Ok(role) => {
                    crew.roles.insert(name.to_owned(), role);
                }
                Err(why) => crew.problems.push((id.to_owned(), why)),
            }
        }
        for (id, why) in bundle.unreadable() {
            if id.as_str().starts_with("crew/") {
                crew.problems.push((id.to_string(), why.clone()));
            }
        }
        crew
    }

    /// The role that the World's doc `id` makes of `name`.
    fn read(&self, name: &str, id: &str, text: &str) -> Result<Role, Phrase> {
        if RESERVED.contains(&name) {
            return Err(Phrase::of(|l| l.crew.reserved(&name)));
        }
        let doc = parse(text)?;
        let role = match self.roles.get(name) {
            Some(builtin) => builtin.clone().overlay(id, doc)?,
            None => Role::new(name, id, doc)?,
        };
        if name == VOICE
            && let Some(work) = role
                .grant
                .functions()
                .iter()
                .find(|f| NOT_IN_TALK.contains(f))
        {
            return Err(Phrase::of(|l| l.crew.no_work(&VOICE, &work)));
        }
        if name != VOICE && role.grant.functions().contains(&bridge::OFFER) {
            return Err(Phrase::of(|l| {
                l.crew.only_voice(&VOICE, &name, &bridge::OFFER)
            }));
        }
        Ok(role)
    }

    pub(crate) fn change(&mut self, name: &str, how: impl FnOnce(&mut Role)) {
        if let Some(role) = self.roles.get_mut(name) {
            how(role);
        }
    }

    /// The role docs that were left out, each with what is wrong with it.
    pub fn problems(&self) -> &[(String, Phrase)] {
        &self.problems
    }

    pub fn role(&self, name: &str) -> Result<&Role, Failure> {
        self.roles.get(name).ok_or_else(|| {
            let doc = format!("crew/{name}.md");
            let broken = self.problems.iter().find(|(id, _)| *id == doc);
            Failure::new(Phrase::with(|lang| match broken {
                Some((id, why)) => format!("{id}: {}", why.is(lang)),
                None => {
                    let crew: Vec<&str> = self.names().collect();
                    lang.crew.no_role(&name, &crew.join(", "))
                }
            }))
        })
    }

    pub fn roles(&self) -> impl Iterator<Item = &Role> {
        self.roles.values()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.roles.keys().map(String::as_str)
    }

    /// The roles that work offered in a conversation may name, by what each may do. A word of a
    /// title picks none there: who offers the work has the list in front of them.
    pub fn to_offer(&self) -> String {
        let named = self.roles.values().filter(|r| r.name != VOICE);
        let line = |r: &Role| match r.name == DEFAULT_ROLE {
            true => format!(
                "  - {} (when you name none): may {}\n",
                r.name,
                r.may("them")
            ),
            false => format!("  - {}: may {}\n", r.name, r.may("them")),
        };
        named.map(line).collect()
    }

    /// The role for a Task that no conversation offered: the one it names, else the first role (by name) one of whose
    /// keywords is a word of its title, else [`DEFAULT_ROLE`].
    pub fn assign(&self, task: &Task) -> (String, Rule) {
        if let Some(role) = &task.role {
            return (role.clone(), Rule::Task);
        }
        let words: BTreeSet<String> = task
            .title
            .split(|c: char| !c.is_alphanumeric() && c != '-')
            .map(str::to_lowercase)
            .collect();
        for role in self.roles.values() {
            if let Some(word) = role.keywords.iter().find(|k| words.contains(k.as_str())) {
                return (role.name.clone(), Rule::Keyword(word.clone()));
            }
        }
        (DEFAULT_ROLE.to_owned(), Rule::Default)
    }
}
