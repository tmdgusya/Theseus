//! The World on disk and the ledger's Tasks. Every write goes through [`Canon`]: proposed by the
//! Captain, approved and verified by the human who agreed to the card, in one commit.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use theseus_canon::{Approver, Author, Bundle, Canon, Change, Concept, ConceptId, Verifier, Vouch};
use theseus_lang::Phrase;
use theseus_ledger::{CONVERSATION, Ledger, TaskId, TaskStatus, files};
use theseus_shield::Shield;

use crate::machine::{Found, Genesis, Line, Plank, World, planks};
use crate::{Error, Result};

/// The World laid down in the home directory on first run. While `world.md` reads exactly so,
/// nobody has written it. A project has no page at all until its owner agrees to one.
pub const STARTER: &str = "---
type: World
title: My ship
status: draft
theseus:
  vision: Write your vision here, in one sentence. Everything Theseus does traces back to it.
---

# My ship

This World was laid down by `theseus` on first run. Edit the vision above, and add Goals under
`goals/` that serve it.
";

const WORLD: &str = "world.md";
/// The rule for everything done in the project.
const PRINCIPLE: &str = "philosophy/what-to-keep-to.md";
/// The same where nothing said which project it was: the question was what wins.
const WINS: &str = "philosophy/what-wins.md";
/// What an agreement writes first, so what there is of a World when it was cut off.
pub(crate) const RULES: [&str; 2] = [PRINCIPLE, WINS];
/// The Goal the first Task serves.
pub const FIRST_GOAL: &str = "goals/first-goal.md";

impl Plank {
    /// The page it is, in the World.
    pub fn path(self, g: &Genesis) -> &'static str {
        match self {
            Plank::Principle if g.project.is_none() => WINS,
            Plank::Principle => PRINCIPLE,
            Plank::World => WORLD,
            Plank::Voyage => FIRST_GOAL,
        }
    }

    fn id(self, g: &Genesis) -> ConceptId {
        ConceptId::new(self.path(g)).expect("a valid path")
    }
}

/// The right to write, held until dropped.
#[derive(Debug)]
pub struct Pen(File);

impl Drop for Pen {
    /// Unlocks rather than only closes: a `git` another thread is just starting may hold a copy
    /// of the descriptor for a moment, and the lock would live on in it.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub struct Ship {
    world: PathBuf,
    ledger: Ledger,
    db: PathBuf,
    /// The role that works the first Task.
    role: String,
}

impl Ship {
    pub fn new(db: &Path, world: &Path, role: &str) -> Result<Ship> {
        Ok(Ship {
            world: world.to_path_buf(),
            ledger: Ledger::open(db)?,
            db: db.to_path_buf(),
            role: role.to_owned(),
        })
    }

    /// Nobody has written this World here. Another branch may have it ([`Ship::elsewhere`]).
    pub fn is_blank(world: &Path) -> bool {
        match files::read_to_string(world.join(WORLD)) {
            Ok(t) => t == STARTER,
            // a World may keep its Vision elsewhere than in `world.md`
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => match Bundle::load(world) {
                Ok(b) => !b.concepts().any(|c| c.is_type("World") || c.is_vision()),
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            },
            Err(_) => false,
        }
    }

    /// Whether git keeps the folder `world` is in, or will be in. If not, an agreement makes a
    /// repository of the World's own ([`Ship::moor`]).
    pub fn in_git(world: &Path) -> bool {
        let at = world.ancestors().find(|d| d.is_dir());
        Shield::ours()
            .git()
            .arg("-C")
            .arg(at.unwrap_or(Path::new(".")))
            .args(["rev-parse", "--is-inside-work-tree"])
            .output()
            .is_ok_and(|o| o.status.success())
    }

    /// Where git has this World when the folder does not: `HEAD` when it was only deleted here,
    /// then the branches, local ones first.
    pub fn elsewhere(world: &Path) -> Vec<String> {
        // the nearest folder there is, for `world` itself may not be
        let Some(at) = world.ancestors().skip(1).find(|d| d.is_dir()) else {
            // `world` relative to the working directory
            return elsewhere(Path::new("."), world);
        };
        match world.strip_prefix(at) {
            Ok(rest) => elsewhere(at, rest),
            Err(_) => Vec::new(),
        }
    }

    /// Makes the place for a World: its folder, and a git repository around it. A project
    /// outside git gets one in the World's folder alone. The caller holds the pen.
    pub fn moor(&self) -> Result<()> {
        std::fs::create_dir_all(&self.world)?;
        if self.git(&["rev-parse", "--is-inside-work-tree"]).is_err() {
            self.git(&["init", "--quiet"])?;
            identify(&self.world);
        } else if self.git(&["check-ignore", "--quiet", WORLD]).is_ok() {
            let page = self.world.join(WORLD);
            let why = Phrase::of(|l| l.first.e_ignored(&page.display()));
            return Err(Error::Told(why));
        }
        Ok(())
    }

    /// The pen: whoever holds it may [`crate::carry_out`]. It is a file lock, so it falls from
    /// the hand of a process that dies. `None`: another process holds it.
    pub fn pen(&self) -> Result<Option<Pen>> {
        let file = File::create(self.db.with_extension("genesis.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Pen(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }

    /// Clears what a crash left between a file and its commit: a plank that reads as this card's
    /// but was never committed goes back to what git has, to be written again. Where a commit hook
    /// changed what was agreed to, the verification is taken back, if the crash came before that.
    /// Anything else on disk is left alone. The caller holds the pen.
    pub fn mend(&self, g: &Genesis) -> Result<()> {
        for p in Plank::ALL {
            if matches!(self.find(g, p)?, Found::Written | Found::Vouched)
                && self.is_dirty(p.path(g))?
            {
                self.git(&["reset", "--quiet", "--", p.path(g)])?;
                if self.git(&["checkout", "--quiet", "--", p.path(g)]).is_err() {
                    std::fs::remove_file(self.world.join(p.path(g)))?;
                }
            }
        }
        if g.agreed.is_some() {
            let mut canon = Canon::open(&self.world)?;
            if let Some(commit) = canon.inscribed(&mark(g))? {
                canon.withdraw_altered(&commit, &pages(g))?;
            }
        }
        self.unsign(g)
    }

    /// Takes the sovereign's name from under what a commit hook made of a page in the commit that
    /// put it there (Genesis.tla `NoNameUnderAHooksWords`).
    fn unsign(&self, g: &Genesis) -> Result<()> {
        let mut ids = Vec::new();
        for p in planks(g) {
            if self.find(g, p)? == Found::Tidied && self.is_stable(p.path(g))? {
                ids.push(p.id(g));
            }
        }
        if !ids.is_empty() {
            Canon::open(&self.world)?.withdraw(&ids)?;
        }
        Ok(())
    }

    fn is_stable(&self, page: &str) -> Result<bool> {
        let world = Bundle::load(&self.world)?;
        let status = world.read(page).map(|c| c.status);
        Ok(status == Some(Some(theseus_canon::Status::Stable)))
    }

    /// `p`, which reads otherwise than the card has it, or lost its verification: a commit hook did
    /// that, if nobody but Theseus was at it since the agreement was written.
    fn by_a_hook(&self, g: &Genesis, p: Plank, agreed: bool) -> Result<Option<Found>> {
        if g.agreed.is_none() {
            return Ok(None);
        }
        let canon = Canon::open(&self.world)?;
        let Some(commit) = canon.inscribed(&mark(g))? else {
            return Ok(None);
        };
        let Some(steps) = canon.untouched(&commit, &p.id(g))? else {
            return Ok(None);
        };
        if agreed {
            return Ok(Canon::is_withdrawn(&steps).then_some(Found::Tidied));
        }
        // it may have left its text out of the commit: then git has what was agreed to
        let has = canon.committed("HEAD", &p.id(g))?;
        let signed = Concept::parse(&p.id(g), &has).and_then(|c| c.status);
        let signed = signed == Some(theseus_canon::Status::Stable);
        Ok(Some(
            match signed && content(&has) == content(&page(g, p)) {
                true => Found::Vouched,
                false => Found::Tidied,
            },
        ))
    }

    fn is_dirty(&self, page: &str) -> Result<bool> {
        Ok(!self.git(&["status", "--porcelain", "--", page])?.is_empty())
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        let out = Shield::ours()
            .git()
            .arg("-C")
            .arg(&self.world)
            .args(args)
            .output()?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            let why = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            Err(Error::Other(format!("git {}: {why}", args[0])))
        }
    }
}

/// Every write to the Canon is a commit, and git refuses one without an identity. Gives a
/// repository Theseus made one of its own when the user has none.
pub fn identify(repository: &Path) {
    let git = |args: &[&str]| {
        Shield::ours()
            .git()
            .arg("-C")
            .arg(repository)
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    for (key, value) in [
        ("user.name", "theseus"),
        ("user.email", "theseus@localhost"),
    ] {
        if !git(&["config", key]) {
            git(&["config", key, value]);
        }
    }
}

fn elsewhere(at: &Path, world: &Path) -> Vec<String> {
    let found = crate::place::in_git(at, &[world]);
    found.into_iter().map(|(name, _)| name).collect()
}

impl World for Ship {
    fn find(&self, g: &Genesis, p: Plank) -> Result<Found> {
        let text = match files::read_to_string(self.world.join(p.path(g))) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Found::Blank),
            Err(e) => return Err(e.into()),
        };
        if p == Plank::World && text == STARTER {
            return Ok(Found::Blank);
        }
        if content(&text) != content(&page(g, p)) {
            return Ok(self.by_a_hook(g, p, false)?.unwrap_or(Found::Hand));
        }
        if self.is_stable(p.path(g))? {
            return Ok(Found::Vouched);
        }
        Ok(self.by_a_hook(g, p, true)?.unwrap_or(Found::Written))
    }

    fn write(&mut self, g: &Genesis) -> Result<()> {
        let mut canon = Canon::open(&self.world)?;
        // `find` saw the World blank. A hand that wrote it since is seen here, and by the Canon from
        // here on
        let starter = match canon.bundle().read(WORLD) {
            Some(page) if page.text() != STARTER => {
                return Err(theseus_canon::Error::Conflict(Plank::World.id(g)).into());
            }
            page => page.is_some(),
        };
        let card = g.agreed.as_ref().map_or(0, |(card, _)| *card);
        let why = format!("the sovereign agreed to the first goal, version {card} of its card");
        let (mut changes, mut vouches) = (Vec::new(), Vec::new());
        for p in Plank::ALL.into_iter().filter(|p| p.needed(g)) {
            if self.find(g, p)? != Found::Blank {
                continue;
            }
            let (id, text) = (p.id(g), page(g, p));
            // their name goes in only with a page that nothing can change on the way
            let safe = !canon.may_change(&id)?;
            // the starter page is replaced; a project has none
            let change = if starter && p == Plank::World {
                Change::Update { id, text }
            } else {
                Change::Create { id, text }
            };
            changes.push(change);
            vouches.push(vouch(g, p).filter(|_| safe));
        }
        let ids = canon.propose_all(changes, &why, Author::Captain)?;
        let picks: Vec<_> = ids.into_iter().zip(vouches).collect();
        for (id, _) in &picks {
            canon.approve(*id, Approver::Human)?;
        }
        canon.inscribe_all(&picks, Some(&mark(g)), |_| Ok::<_, Error>(()))?;
        let ids: Vec<ConceptId> = planks(g).map(|p| p.id(g)).collect();
        Ok(canon.note_left(&ids)?)
    }

    fn vouch(&mut self, g: &Genesis, p: Plank) -> Result<()> {
        let mut canon = Canon::open(&self.world)?;
        canon.verify(&p.id(g), owner())?;
        canon.note_left(&[p.id(g)])?;
        self.unsign(g)
    }

    fn task(&self) -> Result<Option<i64>> {
        for status in [
            TaskStatus::Active,
            TaskStatus::Proposed,
            TaskStatus::Partial,
            TaskStatus::Blocked,
            TaskStatus::Done,
            TaskStatus::Failed,
        ] {
            let found = self
                .ledger
                .tasks(status)?
                .into_iter()
                .find(|t| t.serves == FIRST_GOAL && t.created_by.is_none());
            if let Some(t) = found {
                return Ok(Some(t.id.0));
            }
        }
        Ok(None)
    }

    fn create_task(&mut self, g: &Genesis) -> Result<i64> {
        // Ordered in the conversation (Conversation.tla `Order`), so that what came of it is told
        // there, also when Theseus is opened again.
        let conversation = match self.ledger.conversation()? {
            Some(id) => id,
            None => self.ledger.open_conversation(CONVERSATION, WORLD)?,
        };
        let TaskId(id) = self
            .ledger
            .order_task(conversation, &g.goal, FIRST_GOAL, &self.role)?;
        Ok(id)
    }
}

fn owner() -> Verifier {
    Verifier::Human("owner".into())
}

/// The sovereign's verification of a plank: they gave it when they agreed to the card.
fn vouch(g: &Genesis, p: Plank) -> Option<Vouch> {
    let (_, at) = g.agreed.as_ref().filter(|_| p.vouchable(g))?;
    Some(Vouch {
        by: owner(),
        at: at.clone(),
    })
}

/// The World as an agreement writes it, page by page: what the record says that nobody can have
/// changed there.
pub fn pages(g: &Genesis) -> Vec<(ConceptId, String)> {
    let needed = Plank::ALL.into_iter().filter(|p| p.needed(g));
    let text = |p| vouch(g, p).map_or_else(|| page(g, p), |v| v.on(&page(g, p)));
    needed.map(|p| (p.id(g), text(p))).collect()
}

/// What marks the commit that wrote this card.
fn mark(g: &Genesis) -> String {
    let (card, at) = g.agreed.as_ref().map_or((0, ""), |(c, at)| (*c, at));
    format!("first-goal-{card}-{at}")
}

/// `text` without what verification changes: the status and the list of verifiers.
fn content(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| {
            !["status:", "verified:", "  - {by:"]
                .iter()
                .any(|k| l.starts_with(k))
        })
        .collect()
}

/// Words as a YAML scalar. A JSON string is one.
fn yaml(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// Words as Markdown that reads as those words: what they say is never a link or a heading.
fn prose(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\`*_[]()<>#|~&".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// How a vision begins that nobody has put into words yet.
pub const UNDECIDED: &str = "Not decided yet.";

/// What the page of the first Principle says about it.
fn about_rule(g: &Genesis) -> &'static str {
    match g.project {
        Some(_) => "Holds for everything done here.",
        None => "What wins when two good things conflict.",
    }
}

/// How the line of a World's page begins that says who the project is for.
const WHO: &str = "Who it is for: ";

/// What the sovereign decided about the project, as far as `world.md` says it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decided {
    pub vision: Option<String>,
    pub who: Option<String>,
}

/// How the lines of a goal's page begin that say what holds for that goal alone.
const FOR_GOAL: [(Line, &str); 3] = [
    (Line::Why, "What gets better: "),
    (Line::Who, WHO),
    (Line::Rule, "What to keep to: "),
];

/// What the sovereign said that holds for the goal `id` alone, each line with what it is about.
pub fn for_goal(bundle: &Bundle, id: &str) -> Vec<String> {
    let page = bundle.read(id).filter(|c| c.is_type("Goal"));
    page.map_or_else(Vec::new, of_goal)
}

fn of_goal(page: &Concept) -> Vec<String> {
    let lines = page.body().lines();
    lines
        .filter(|l| FOR_GOAL.iter().any(|(_, name)| l.starts_with(name)))
        .map(said)
        .collect()
}

/// Reads back what [`page`] wrote, or what somebody wrote in its place. What nobody has decided
/// yet is left out.
pub fn decided(bundle: &Bundle) -> Decided {
    let world = bundle.read(WORLD).filter(|c| c.text() != STARTER);
    world.map_or_else(Decided::default, told)
}

fn line(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn told(world: &Concept) -> Decided {
    let vision = world.vision.as_deref().map(line);
    let who = world.body().lines().find_map(|l| l.strip_prefix(WHO));
    Decided {
        vision: vision.filter(|v| !v.is_empty() && !v.starts_with(UNDECIDED)),
        who: who.map(|w| line(&said(w))).filter(|w| !w.is_empty()),
    }
}

/// What `c` says is what the sovereign agreed to on the card of the first goal. Only the words
/// that are told as theirs count, so a page that an earlier Theseus laid out otherwise does too.
pub(crate) fn agreed(g: &Genesis, c: &Concept) -> bool {
    let is = |now: Option<&String>, agreed: Option<&str>| now.cloned() == agreed.map(line);
    match c.id.as_str() {
        _ if g.agreed.is_none() => false,
        WORLD => {
            let now = told(c);
            is(now.vision.as_ref(), g.holds(Line::Why, true))
                && is(now.who.as_ref(), g.holds(Line::Who, true))
        }
        FIRST_GOAL => {
            let lines = FOR_GOAL.iter().filter_map(|(q, name)| {
                let said = g.holds(*q, false)?;
                Some(line(&format!("{name}{said}")))
            });
            of_goal(c).iter().map(|l| line(l)).eq(lines)
        }
        id if id == Plank::Principle.path(g) => {
            let rule = g.holds(Line::Rule, true).map(line);
            rule.is_some()
                && c.title.as_deref().map(line) == rule
                && c.description.as_deref() == Some(about_rule(g))
        }
        _ => false,
    }
}

/// The words that [`prose`] wrote so.
fn said(prose: &str) -> String {
    let mut out = String::new();
    let mut chars = prose.chars().peekable();
    while let Some(c) = chars.next() {
        let escaped = chars.next_if(|next| c == '\\' && next.is_ascii_punctuation());
        out.push(escaped.unwrap_or(c));
    }
    out
}

/// The whole file of a plank. The same card always gives the same text, which is how a plank is
/// known again after a crash.
fn page(g: &Genesis, p: Plank) -> String {
    let at = g.agreed.as_ref().map_or("", |(_, at)| at);
    let made = format!("generated: {{by: \"theseus/genesis\", at: \"{at}\"}}");
    let goal = &g.goal;
    match p {
        Plank::Principle => {
            let rule = g.rule.text().unwrap_or_default();
            let about = about_rule(g);
            let more = match g.project {
                Some(_) => "",
                None => "\nThis wins when two good things conflict.\n",
            };
            format!(
                "---\ntype: Principle\ntitle: {}\ndescription: {about}\nstatus: draft\n{made}\n---\n\n{}\n{more}",
                yaml(rule),
                prose(rule),
            )
        }
        Plank::World => {
            let vision = match g.holds(Line::Why, true) {
                Some(why) => why.to_owned(),
                None => format!("{UNDECIDED} The first goal is: {goal}"),
            };
            let mut body = format!("{}\n", prose(&vision));
            if let Some(who) = g.holds(Line::Who, true) {
                body.push_str(&format!("\n{WHO}{}\n", prose(who)));
            }
            let grounds = if g.holds(Line::Rule, true).is_some() {
                format!(
                    "  relations:\n    - {{rel: grounded_in, to: {}}}\n",
                    Plank::Principle.path(g)
                )
            } else {
                String::new()
            };
            format!(
                "---\ntype: World\ntitle: {}\nstatus: draft\n{made}\ntheseus:\n  vision: {}\n{grounds}---\n\n{body}",
                yaml(g.project.as_ref().unwrap_or(goal)),
                yaml(&vision),
            )
        }
        Plank::Voyage => {
            let mut body = format!("{}\n", prose(goal));
            for (line, name) in FOR_GOAL {
                if let Some(said) = g.holds(line, false) {
                    body.push_str(&format!("\n{name}{}\n", prose(said)));
                }
            }
            format!(
                "---\ntype: Goal\ntitle: {}\nstatus: draft\n{made}\ntheseus:\n  horizon: voyage\n  relations:\n    - {{rel: serves, to: ../{WORLD}}}\n---\n\n{body}",
                yaml(goal),
            )
        }
    }
}
