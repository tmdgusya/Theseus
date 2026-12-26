use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use std::{fmt, fs, io};

use chrono::NaiveDate;
use theseus_lang::{Lang, Phrase};
use theseus_ledger::files;

use crate::bundle::{Bundle, Concept, Diagnostic, Status};
use crate::git::{COMMIT, git, git_within};
use crate::history::{Commit, History};
use crate::id::ConceptId;

/// A change to the Canon. There is no delete: charter article 3 replaces removal with
/// deprecation plus `superseded_by`, so a deletion cannot even be proposed.
///
/// ```compile_fail
/// let id = theseus_canon::ConceptId::new("a.md").unwrap();
/// let _ = theseus_canon::Change::Delete { id };
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A new file. `text` is the whole file and must declare `status: draft`.
    Create { id: ConceptId, text: String },
    /// Replaces a draft or stable concept. New content is unverified, so it must be `status: draft`.
    Update { id: ConceptId, text: String },
    Deprecate {
        id: ConceptId,
        superseded_by: ConceptId,
    },
}

impl Change {
    /// The change a record names field by field: `op` (`create`, `update` or `deprecate`), `id`,
    /// and `text` or `supersededBy`.
    pub fn from_fields<'a>(field: impl Fn(&str) -> Option<&'a str>) -> Result<Self, String> {
        let text =
            |name: &str| field(name).ok_or_else(|| format!("change.{name} must be a string"));
        let id =
            |name: &str| ConceptId::new(text(name)?).map_err(|e| format!("change.{name}: {e}"));
        match text("op")? {
            "create" => Ok(Self::Create {
                id: id("id")?,
                text: text("text")?.to_owned(),
            }),
            "update" => Ok(Self::Update {
                id: id("id")?,
                text: text("text")?.to_owned(),
            }),
            "deprecate" => Ok(Self::Deprecate {
                id: id("id")?,
                superseded_by: id("supersededBy")?,
            }),
            op => Err(format!(
                "change.op must be create, update or deprecate, not {op:?}"
            )),
        }
    }

    /// What the target reads like once the change is made to `base`.
    pub fn after(&self, base: &str) -> String {
        match self {
            Self::Create { text, .. } | Self::Update { text, .. } => text.clone(),
            Self::Deprecate { id, superseded_by } => deprecated(base, id, superseded_by),
        }
    }

    pub fn target(&self) -> &ConceptId {
        match self {
            Self::Create { id, .. } | Self::Update { id, .. } | Self::Deprecate { id, .. } => id,
        }
    }

    fn verb(&self) -> &'static str {
        match self {
            Self::Create { .. } => "Creation",
            Self::Update { .. } => "Update",
            Self::Deprecate { .. } => "Deprecation",
        }
    }
}

/// Who may author a proposal (Canon.tla `Authors`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Author {
    Crew,
    Captain,
    /// The sovereign, in their own words. The Captain approves it: no author approves their own.
    Human,
}

/// Who may approve one (Canon.tla `Approve`). Only `Human` approves Philosophy and Vision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Approver {
    Captain,
    Human,
}

impl fmt::Display for Author {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Crew => "crew",
            Self::Captain => "captain",
            Self::Human => "human",
        })
    }
}

impl fmt::Display for Approver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Captain => "captain",
            Self::Human => "human",
        })
    }
}

/// Who signs a `verified` entry (Canon.tla `Verifiers`, plus the machine checks that charter
/// article 4 admits). Written `human:<name>`, `process:<name>`, `captain`, or `auditor`; a name is
/// ASCII letters, digits, and `-_.@`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verifier {
    /// The sovereign. Only a human's verification makes Philosophy or Vision stable.
    Human(String),
    /// A machine check, such as the model checker passing a specification (`process:tlc`).
    Process(String),
    Captain,
    Auditor,
}

impl Verifier {
    pub fn is_human(&self) -> bool {
        matches!(self, Self::Human(_))
    }

    /// Charter article 4: nothing verifies itself. A crew has no name to verify under.
    fn wrote(&self, author: Author) -> bool {
        matches!(
            (author, self),
            (Author::Captain, Self::Captain) | (Author::Human, Self::Human(_))
        )
    }

    /// The name goes into a commit trailer and into YAML, so it cannot carry a line break or a quote.
    fn is_well_formed(&self) -> bool {
        match self {
            Self::Human(name) | Self::Process(name) => {
                !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_.@".contains(c))
            }
            Self::Captain | Self::Auditor => true,
        }
    }
}

impl fmt::Display for Verifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Human(name) => write!(f, "human:{name}"),
            Self::Process(name) => write!(f, "process:{name}"),
            Self::Captain => f.write_str("captain"),
            Self::Auditor => f.write_str("auditor"),
        }
    }
}

impl std::str::FromStr for Verifier {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self, Error> {
        let parsed = match s.split_once(':') {
            Some(("human", name)) => Some(Self::Human(name.to_owned())),
            Some(("process", name)) => Some(Self::Process(name.to_owned())),
            Some(_) => None,
            None => [Self::Captain, Self::Auditor]
                .into_iter()
                .find(|v| v.to_string() == s),
        };
        parsed
            .filter(Self::is_well_formed)
            .ok_or_else(|| Error::BadVerifier(s.to_owned()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProposalId(u64);

impl fmt::Display for ProposalId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "proposal #{}", self.0)
    }
}

/// Canon.tla `props[p].state`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposalState {
    Open,
    Approved(Approver),
    Applied { approver: Approver, commit: String },
    Rejected(String),
}

#[derive(Clone, Debug)]
pub struct Proposal {
    pub id: ProposalId,
    pub change: Change,
    pub rationale: String,
    pub by: Author,
    pub state: ProposalState,
    /// Charter article 1 applies: the target is, or would become, Philosophy or Vision.
    pub sovereign: bool,
    /// The target's text when proposed. Inscribe refuses if it has changed since.
    base: Option<String>,
}

/// A proposal kept outside this process, as it was when it was made and decided.
#[derive(Clone, Debug)]
pub struct Kept {
    pub change: Change,
    pub rationale: String,
    pub by: Author,
    pub sovereign: bool,
    /// The target's text when proposed; `None`: there was no such file.
    pub base: Option<String>,
}

/// The sovereign's verification of what they approve, in the commit that writes it. They saw it as
/// it is and said yes, so nothing is left to look at again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vouch {
    pub by: Verifier,
    /// When they said so, as `%Y-%m-%dT%H:%M:%SZ`.
    pub at: String,
}

impl Vouch {
    /// `text` as it reads with this verification: stable, and with who vouched for it.
    pub fn on(&self, text: &str) -> String {
        with_verification(text, &self.by, &self.at, true)
    }
}

/// The right to write the Canon of one work tree, held until dropped (Canon.tla `pen`). It is a
/// lock on a file in the git directory, so it falls from the hand of a process that dies.
#[derive(Debug)]
pub struct Pen(fs::File);

impl Drop for Pen {
    /// Unlocks rather than only closes: a `git` another thread is just starting may hold a copy
    /// of the descriptor for a moment, and the lock would live on in it.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// What `propose` would decide about a change, decided without storing anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub title: String,
    /// Charter article 1 applies: the target is, or would become, Philosophy, Vision or a rule the
    /// user keeps.
    pub sovereign: bool,
    /// The target is, or would become, such a rule.
    pub way: bool,
}

/// A calendar day, the name of a logbook page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LogDate(NaiveDate);

impl std::str::FromStr for LogDate {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self, Error> {
        NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .map(Self)
            .map_err(|_| Error::BadDate(s.to_owned()))
    }
}

impl fmt::Display for LogDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.format("%Y-%m-%d"))
    }
}

/// Why the World could not be read or changed.
#[derive(Debug)]
pub enum Error {
    UnknownProposal(ProposalId),
    NotOpen(ProposalId),
    NotApproved(ProposalId),
    SelfApproval(ProposalId),
    NeedsHuman(ProposalId),
    Apart(ProposalId),
    NotMarkdown(ConceptId),
    Exists(ConceptId),
    Missing(ConceptId),
    Deprecated(ConceptId),
    Sealed(ConceptId),
    NotDraft(ConceptId),
    NotLogbook(ConceptId),
    Conflict(ConceptId),
    SelfVerification(ConceptId),
    AlreadyVerified(ConceptId, Verifier),
    Uncommitted(ConceptId),
    Dirty(ConceptId),
    Staged(ConceptId),
    /// `why` stopped a change, and somebody had written on the page meanwhile.
    Meanwhile {
        id: ConceptId,
        blob: String,
        why: Box<Error>,
    },
    PenHeld,
    NoStatus(ConceptId),
    BadVerifier(String),
    Invalid(Vec<Diagnostic>),
    BadDate(String),
    Io(io::Error),
    Git(Phrase),
    /// Git's records are locked or gone: once that is mended, the same goes through.
    Halted(Phrase),
    /// Git was stopped at this command, after it took so long.
    Slow(String, Duration),
    Unsigned(String),
    Terminal(String),
}

impl Error {
    /// What went wrong, for whoever reads it on the bridge.
    pub fn said(&self, lang: Lang) -> String {
        let t = &lang.canon;
        match self {
            Error::UnknownProposal(id) => t.unknown(id),
            Error::NotOpen(id) => t.not_open(id),
            Error::NotApproved(id) => t.not_approved(id),
            Error::SelfApproval(id) => t.self_approval(id),
            Error::NeedsHuman(id) => t.needs_human(id),
            Error::Apart(id) => t.apart(id),
            Error::NotMarkdown(id) => t.not_markdown(id),
            Error::Exists(id) => t.exists(id),
            Error::Missing(id) => t.missing(id),
            Error::Deprecated(id) => t.deprecated(id),
            Error::Sealed(id) => t.sealed(id),
            Error::NotDraft(id) => t.not_draft(id),
            Error::NotLogbook(id) => t.not_logbook(id),
            Error::Conflict(id) => t.conflict(id),
            Error::SelfVerification(id) => t.self_verification(id),
            Error::AlreadyVerified(id, by) => t.already_verified(id, by),
            Error::Uncommitted(id) => t.uncommitted(id),
            Error::Dirty(id) => t.dirty(id),
            Error::Staged(id) => t.staged(id),
            Error::Meanwhile { id, blob, why } => t.meanwhile(&why.said(lang), id, blob),
            Error::PenHeld => t.pen_held.into(),
            Error::NoStatus(id) => t.no_status(id),
            Error::Invalid(all) => t.breaks(&list(all, lang)),
            // an error of the file system by what it means to whoever reads it
            Error::Io(e) => match e.kind() {
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => t.disk_full.into(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                    t.folder_read_only.into()
                }
                _ => e.to_string(),
            },
            Error::Git(said) | Error::Halted(said) => said.is(lang).into(),
            Error::Slow(what, limit) => {
                let limit = match limit.as_secs() {
                    s if s >= 120 => t.long_minutes(s / 60),
                    s => t.seconds(s as usize),
                };
                t.slow(what, &limit)
            }
            Error::Unsigned(said) => t.unsigned(said),
            Error::Terminal(said) => t.terminal(said),
            // only the command line and a crew name these
            Error::BadVerifier(name) => format!(
                "not a verifier: {name:?} (human:<name>, process:<name>, captain, or auditor)"
            ),
            Error::BadDate(date) => format!("not a YYYY-MM-DD date: {date:?}"),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.said(Lang::En))
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

impl From<Error> for Phrase {
    fn from(e: Error) -> Phrase {
        Phrase::with(|lang| e.said(lang))
    }
}

fn list(diagnostics: &[Diagnostic], lang: Lang) -> String {
    let all: Vec<_> = diagnostics.iter().map(|d| d.said(lang)).collect();
    all.join("; ")
}

/// A Canon on disk: the bundle, the proposals waiting on it, and the only way to write it.
#[derive(Debug)]
pub struct Canon {
    bundle: Bundle,
    proposals: Vec<Proposal>,
    commit_limit: Duration,
}

/// A change checked against a bundle and ready to write.
struct Candidate {
    text: String,
    title: String,
    sovereign: bool,
    way: bool,
}

impl Canon {
    /// Opens the bundle at `root`, a directory inside a git work tree.
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            bundle: Bundle::load(root)?,
            proposals: Vec::new(),
            commit_limit: COMMIT,
        })
    }

    pub fn bundle(&self) -> &Bundle {
        &self.bundle
    }

    pub fn proposal(&self, id: ProposalId) -> Option<&Proposal> {
        self.proposals.iter().find(|p| p.id == id)
    }

    /// The commits that touched `id`, newest first, following renames.
    pub fn history(&self, id: &ConceptId) -> Result<Vec<Commit>, Error> {
        Ok(History::new(self.root()).of(id)?.list)
    }

    /// The checks of [`Canon::propose`] alone: whether the change is valid against the current
    /// bundle, and whether it is sovereign. Nothing is stored.
    pub fn check(&self, change: &Change) -> Result<Checked, Error> {
        let candidate = check(&self.bundle, change)?;
        Ok(Checked {
            title: candidate.title,
            sovereign: candidate.sovereign,
            way: candidate.way,
        })
    }

    /// Canon.tla `Propose`: checks the change against the current bundle and stores it open.
    /// The Canon itself does not change.
    pub fn propose(
        &mut self,
        change: Change,
        rationale: impl Into<String>,
        by: Author,
    ) -> Result<ProposalId, Error> {
        let candidate = check(&self.bundle, &change)?;
        Ok(self.open_new(change, rationale.into(), by, candidate.sovereign))
    }

    /// [`Canon::propose`] for changes that belong together, for [`Canon::inscribe_all`]: each may
    /// link to what the ones before it bring.
    pub fn propose_all(
        &mut self,
        changes: Vec<Change>,
        rationale: &str,
        by: Author,
    ) -> Result<Vec<ProposalId>, Error> {
        let mut after = self.bundle.clone();
        let mut checked = Vec::new();
        for change in changes {
            let candidate = check(&after, &change)?;
            after = after.with(change.target(), candidate.text);
            checked.push((change, candidate.sovereign));
        }
        Ok((checked.into_iter())
            .map(|(change, sovereign)| self.open_new(change, rationale.into(), by, sovereign))
            .collect())
    }

    fn open_new(
        &mut self,
        change: Change,
        rationale: String,
        by: Author,
        sovereign: bool,
    ) -> ProposalId {
        let base = self.bundle.markdown(change.target().as_str());
        let base = base.map(str::to_owned);
        self.restore(Kept {
            change,
            rationale,
            by,
            sovereign,
            base,
        })
    }

    /// Canon.tla `Approve`: never by the author, and only by a human for Philosophy or Vision.
    pub fn approve(&mut self, id: ProposalId, approver: Approver) -> Result<(), Error> {
        let p = self.open_proposal(id)?;
        if matches!(
            (p.by, approver),
            (Author::Captain, Approver::Captain) | (Author::Human, Approver::Human)
        ) {
            return Err(Error::SelfApproval(id));
        }
        if p.sovereign && approver != Approver::Human {
            return Err(Error::NeedsHuman(id));
        }
        p.state = ProposalState::Approved(approver);
        Ok(())
    }

    /// Canon.tla `Reject`.
    pub fn reject(&mut self, id: ProposalId, reason: impl Into<String>) -> Result<(), Error> {
        self.open_proposal(id)?.state = ProposalState::Rejected(reason.into());
        Ok(())
    }

    /// Canon.tla `Inscribe`, the only path that writes the Canon. Re-checks the approved change
    /// against the bundle as it is on disk now, writes the file and the directory's `log.md`
    /// atomically, and commits both. A creation also joins its directory's `index.md`, when there
    /// is one, in the same commit. A change that no longer fits is rejected; an I/O or git
    /// failure restores the files and leaves the proposal approved, so it can be retried.
    pub fn inscribe(&mut self, id: ProposalId) -> Result<String, Error> {
        self.inscribe_marked(id, None, |_| Ok(()))
    }

    /// [`Canon::inscribe`] for a caller that must survive a crash between its own records and the
    /// commit. `mark` goes into the commit, where [`Canon::inscribed`] finds it. `begin` is given
    /// the files and what they will hold after the recheck and before any is written; its error
    /// stops the inscription there, with the proposal still approved.
    pub fn inscribe_marked<E: From<Error>>(
        &mut self,
        id: ProposalId,
        mark: Option<&str>,
        begin: impl FnOnce(&[(ConceptId, String)]) -> Result<(), E>,
    ) -> Result<String, E> {
        self.inscribe_all(&[(id, None)], mark, begin)
    }

    /// [`Canon::inscribe_marked`] for several changes that were approved together: one commit has
    /// all of them or none. A change with a [`Vouch`] is written verified, if it says what the
    /// sovereign wants ([`Concept::is_wanted`]): Canon.tla `Commit` where `whole`. That is for pages
    /// that nothing changes on the way ([`Canon::may_change`]). If something does all the same, a
    /// second commit withdraws the verification ([`Canon::withdraw_altered`]).
    pub fn inscribe_all<E: From<Error>>(
        &mut self,
        picks: &[(ProposalId, Option<Vouch>)],
        mark: Option<&str>,
        begin: impl FnOnce(&[(ConceptId, String)]) -> Result<(), E>,
    ) -> Result<String, E> {
        let current = Bundle::load(self.root()).map_err(Error::from)?;
        let mut after = current.clone();
        let mut touched: Vec<ConceptId> = Vec::new();
        let mut seen: Vec<(ConceptId, String)> = Vec::new();
        let mut verifiers: Vec<String> = Vec::new();
        let (mut subjects, mut reasons) = (Vec::new(), Vec::new());
        let mut hands = None;
        for (id, vouch) in picks {
            let p = self
                .proposal(*id)
                .ok_or(Error::UnknownProposal(*id))?
                .clone();
            let ProposalState::Approved(approver) = p.state else {
                return Err(Error::NotApproved(*id).into());
            };
            if *hands.get_or_insert((p.by, approver)) != (p.by, approver) {
                return Err(Error::Apart(*id).into());
            }
            let target = p.change.target();
            let checked = if current.markdown(target.as_str()) != p.base.as_deref() {
                Err(Error::Conflict(target.clone()))
            } else {
                check(&after, &p.change)
            };
            let candidate = match checked {
                Ok(c) => c,
                Err(e) => {
                    self.proposals[index(*id)].state = ProposalState::Rejected(e.to_string());
                    return Err(e.into());
                }
            };
            let is_new = matches!(p.change, Change::Create { .. });
            let mut note = format!(" — {}", one_line(&p.rationale));
            let mut text = candidate.text;
            let wanted = !matches!(p.change, Change::Deprecate { .. })
                && after
                    .with(target, text.clone())
                    .read(target.as_str())
                    .is_some_and(Concept::is_wanted);
            if let Some(vouch) = vouch.as_ref().filter(|_| wanted) {
                let by = &vouch.by;
                if approver != Approver::Human || !by.is_human() {
                    return Err(Error::NeedsHuman(*id).into());
                }
                if !by.is_well_formed() {
                    return Err(Error::BadVerifier(by.to_string()).into());
                }
                if by.wrote(p.by) {
                    return Err(Error::SelfVerification(target.clone()).into());
                }
                text = vouch.on(&text);
                let recorded = after.with(target, text.clone());
                let recorded = recorded.read(target.as_str()).is_some_and(|c| {
                    c.status == Some(Status::Stable)
                        && (c.verified.last())
                            .is_some_and(|v| v.by == by.to_string() && v.at == vouch.at)
                });
                if !recorded {
                    return Err(unappendable(target).into());
                }
                note.push_str(&format!("; verified by {by}"));
                seen.push((target.clone(), text.clone()));
                if !verifiers.contains(&by.to_string()) {
                    verifiers.push(by.to_string());
                }
            }
            let mut put = |after: &mut Bundle, (id, text): (ConceptId, String)| {
                *after = after.with(&id, text);
                if !touched.contains(&id) {
                    touched.push(id);
                }
            };
            put(&mut after, (target.clone(), text));
            if let Some(entry) = is_new
                .then(|| index_entry(&after, target, &candidate.title))
                .flatten()
            {
                put(&mut after, entry);
            }
            let verb = p.change.verb();
            let entry = Entry {
                verb,
                target,
                title: &candidate.title,
                note: &note,
            };
            let entry = log_write(&after, &entry);
            put(&mut after, entry);
            subjects.push(format!("{} {target}", verb.to_lowercase()));
            let reason = p.rationale.trim().to_owned();
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        }
        let Some((by, approver)) = hands else {
            return Err(Error::Git(Phrase::of(|l| l.git.nothing_to_write)).into());
        };
        let mut message = format!(
            "canon: {}\n\n{}\n\nProposed-by: {by}\nApproved-by: {approver}\n",
            subjects.join(", "),
            reasons.join("\n\n"),
        );
        for by in &verifiers {
            message.push_str(&format!("Verified-by: {by}\n"));
        }
        for (id, _) in &seen {
            message.push_str(&format!("{VERIFIED}: {id}\n"));
        }
        if let Some(mark) = mark {
            message.push_str(&format!("{MARK}: {mark}\n"));
        }
        let text = |id: &ConceptId| after.markdown(id.as_str()).unwrap_or_default().to_owned();
        let writes: Vec<_> = (touched.into_iter())
            .map(|id| (id.clone(), text(&id)))
            .collect();
        begin(&writes)?;
        let written = self.write_and_commit(&current, writes, &message);
        if let Err(e @ Error::Exists(at)) = &written {
            for (id, _) in picks {
                let p = &mut self.proposals[index(*id)];
                if p.change.target() == at || picks.len() == 1 {
                    p.state = ProposalState::Rejected(e.to_string());
                }
            }
        }
        let commit = written?;
        for (id, _) in picks {
            self.proposals[index(*id)].state = ProposalState::Applied {
                approver,
                commit: commit.clone(),
            };
        }
        self.withdraw_altered(&commit, &seen)?;
        Ok(commit)
    }

    /// Takes back a verification that went into `commit` with a page that says something else than
    /// `seen`, because a commit hook changed it: nobody vouched for that (Canon.tla
    /// `VerifiedAsShown`). Such a page is a draft again. For [`Canon::inscribe_all`], and for its
    /// caller after a crash between the two commits. `None`: every page is as it was seen, or
    /// has changed since.
    pub fn withdraw_altered(
        &mut self,
        commit: &str,
        seen: &[(ConceptId, String)],
    ) -> Result<Option<String>, Error> {
        let current = Bundle::load(self.root())?;
        let mut altered = Vec::new();
        let format = format!("--format=%(trailers:key={VERIFIED},valueonly)");
        let vouched = git(self.root(), &["show", "--no-patch", &format, commit])?;
        let vouched = |id: &ConceptId| vouched.lines().any(|l| l.trim() == id.as_str());
        for (id, text) in seen.iter().filter(|(id, _)| vouched(id)) {
            let has = self.committed(commit, id)?;
            let page = current.read(id.as_str());
            let still = page.filter(|c| {
                same(c.text(), &has) && (c.status == Some(Status::Stable) || !c.verified.is_empty())
            });
            if still.is_some() && !same(&has, text) {
                altered.push(id.clone());
            }
        }
        self.withdraw(&altered)
    }

    /// Takes back every verification of `ids`, whose content a commit hook changed: each is a draft
    /// again. `None`: none of them is there.
    pub fn withdraw(&mut self, ids: &[ConceptId]) -> Result<Option<String>, Error> {
        let current = Bundle::load(self.root())?;
        let mut after = current.clone();
        let mut altered = Vec::new();
        for id in ids {
            let Some(page) = current.read(id.as_str()) else {
                continue;
            };
            let mut front = Front::new(page.text());
            front.set("status", vec!["status: draft".into()], None);
            // what was verified before this content is void as well
            front.set("verified", Vec::new(), None);
            after = after.with(id, front.text());
            let is_draft = after
                .read(id.as_str())
                .is_some_and(|c| c.status == Some(Status::Draft) && c.verified.is_empty());
            if !is_draft {
                return Err(unappendable(id));
            }
            let title = page
                .title
                .as_deref()
                .map_or_else(|| id.to_string(), one_line);
            let entry = Entry {
                verb: "Withdrawal",
                target: id,
                title: &title,
                note: " — a commit hook changed what was approved; a draft again",
            };
            let (log, text) = log_write(&after, &entry);
            after = after.with(&log, text);
            altered.extend([id.clone(), log]);
        }
        let Some(first) = altered.first() else {
            return Ok(None);
        };
        let author = provenance(self.root(), first)?.author;
        let by = author.map_or_else(String::new, |a| format!("\nProposed-by: {a}\n"));
        altered.sort();
        altered.dedup();
        let ids = altered.iter().filter(|id| !id.as_str().ends_with("log.md"));
        let ids: Vec<_> = ids.map(ToString::to_string).collect();
        let message = format!(
            "{WITHDRAWN}{}\n\nA commit hook changed what was approved, so nobody has vouched for what it says now.\n{by}",
            ids.join(", ")
        );
        let text = |id: &ConceptId| after.markdown(id.as_str()).unwrap_or_default().to_owned();
        let writes = altered.iter().map(|id| (id.clone(), text(id))).collect();
        self.write_and_commit(&current, writes, &message).map(Some)
    }

    /// Canon.tla `Verify`: `by` vouches for the committed content of `id`. Appends `{by, at}` to
    /// its `verified` list and commits that alone, with a `Verified-by` trailer and a `log.md`
    /// entry. The concept becomes stable, except that Philosophy and Vision (charter article 1)
    /// stay draft until a human is among the verifiers of the current content. The content's
    /// author cannot verify it, and each verifier counts once until the content changes.
    pub fn verify(&mut self, id: &ConceptId, by: Verifier) -> Result<String, Error> {
        let current = Bundle::load(self.root())?;
        let writes = self.verification(&current, id, &by)?;
        self.write_and_commit(&current, writes, &verified_by(id, &by))
    }

    /// Canon.tla `Vouch`: the verification that goes with a pick. The sovereign saw `shown` and
    /// approved it, so `by` verifies `id` if it says what they want ([`Concept::is_wanted`]) and
    /// still reads as `shown`. `None`: nothing is due, because it is verified already, or does not
    /// say what they want, or somebody made it different. `begin` is as in
    /// [`Canon::inscribe_marked`]. The caller holds the pen.
    pub fn vouch<E: From<Error>>(
        &mut self,
        id: &ConceptId,
        by: Verifier,
        shown: &str,
        begin: impl FnOnce(&[(ConceptId, String)]) -> Result<(), E>,
    ) -> Result<Option<String>, E> {
        let current = Bundle::load(self.root()).map_err(Error::from)?;
        let as_shown = |c: &Concept| c.is_wanted() && same(c.text(), shown);
        if !current.read(id.as_str()).is_some_and(as_shown) {
            return Ok(None);
        }
        let writes = match self.verification(&current, id, &by) {
            Ok(writes) => writes,
            Err(Error::Uncommitted(_) | Error::AlreadyVerified(..) | Error::Deprecated(_)) => {
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        begin(&writes)?;
        let commit = self.write_and_commit(&current, writes, &verified_by(id, &by))?;
        Ok(Some(commit))
    }

    /// The files of a verification of `id` by `by`, checked and not yet written.
    fn verification(
        &self,
        current: &Bundle,
        id: &ConceptId,
        by: &Verifier,
    ) -> Result<Vec<(ConceptId, String)>, Error> {
        if !by.is_well_formed() {
            return Err(Error::BadVerifier(by.to_string()));
        }
        let concept = live(current.read(id.as_str()), id)?;
        let Some(status @ (Status::Draft | Status::Stable)) = concept.status else {
            return Err(Error::NoStatus(id.clone()));
        };
        if !self.is_clean(id)? {
            return Err(Error::Uncommitted(id.clone()));
        }
        let Provenance {
            author,
            verified_by,
        } = provenance(self.root(), id)?;
        if author.is_some_and(|a| by.wrote(a)) {
            return Err(Error::SelfVerification(id.clone()));
        }
        if verified_by.contains(by) {
            return Err(Error::AlreadyVerified(id.clone(), by.clone()));
        }
        let stable =
            !concept.is_sovereign() || by.is_human() || verified_by.iter().any(Verifier::is_human);
        let promoted = stable && status == Status::Draft;
        let at = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let text = with_verification(concept.text(), by, &at, promoted);
        let after = current.with(id, text.clone());
        new_diagnostics(current, &after)?;
        let recorded = after.read(id.as_str()).is_some_and(|c| {
            c.verified.len() == concept.verified.len() + 1
                && c.verified
                    .last()
                    .is_some_and(|v| v.by == by.to_string() && v.at == at)
                && c.status == Some(if promoted { Status::Stable } else { status })
        });
        if !recorded {
            return Err(unappendable(id));
        }
        let title = concept
            .title
            .as_deref()
            .map_or_else(|| id.to_string(), one_line);
        let note = format!(" — by {by}{}", if promoted { "; now stable" } else { "" });
        let entry = Entry {
            verb: "Verification",
            target: id,
            title: &title,
            note: &note,
        };
        Ok(vec![(id.clone(), text), log_write(current, &entry)])
    }

    /// Seals a day's logbook at `logbook/<date>.md`. A sealed page never reopens: sealing the
    /// same date again is refused, and so is any later proposal against it. The page is created
    /// only if it is still absent, so of two concurrent seals of one date exactly one lands.
    pub fn seal_logbook(&mut self, date: LogDate, markdown: &str) -> Result<String, Error> {
        let current = Bundle::load(self.root())?;
        let id =
            ConceptId::new(&format!("logbook/{date}.md")).expect("a date is a valid path segment");
        if current.contains_file(id.as_str()) {
            return Err(Error::Sealed(id));
        }
        let after = current.with(&id, markdown.to_owned());
        let page = after.read(id.as_str());
        if !page.is_some_and(|c| c.is_type("Logbook")) {
            return Err(Error::NotLogbook(id));
        }
        let title = page
            .and_then(|c| c.title.clone())
            .unwrap_or_else(|| format!("Logbook {date}"));
        new_diagnostics(&current, &after)?;
        let entry = Entry {
            verb: "Seal",
            target: &id,
            title: &title,
            note: "",
        };
        let message = format!("canon: seal logbook {date}\n");
        let writes = vec![
            (id.clone(), markdown.to_owned()),
            log_write(&current, &entry),
        ];
        self.write_and_commit(&current, writes, &message)
            .map_err(|e| match e {
                Error::Exists(at) => Error::Sealed(at),
                e => e,
            })
    }

    fn root(&self) -> &Path {
        self.bundle.root()
    }

    fn open_proposal(&mut self, id: ProposalId) -> Result<&mut Proposal, Error> {
        let p = self
            .proposals
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(Error::UnknownProposal(id))?;
        if p.state != ProposalState::Open {
            return Err(Error::NotOpen(id));
        }
        Ok(p)
    }

    /// Takes a proposal kept elsewhere back in, open, with the base it was made against. The
    /// recheck in [`Canon::inscribe`] decides whether it still fits.
    pub fn restore(&mut self, kept: Kept) -> ProposalId {
        let id = ProposalId(self.proposals.len() as u64 + 1);
        self.proposals.push(Proposal {
            id,
            change: kept.change,
            rationale: kept.rationale,
            by: kept.by,
            state: ProposalState::Open,
            sovereign: kept.sovereign,
            base: kept.base,
        });
        id
    }

    /// Takes the pen, waiting up to `patience` for whoever holds it.
    pub fn pen(&self, patience: Duration) -> Result<Pen, Error> {
        let dir = git(self.root(), &["rev-parse", "--absolute-git-dir"])?;
        let how = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .to_owned();
        let file = files::open_with(&how, &Path::new(dir.trim_end()).join("theseus-canon.lock"))?;
        let until = Instant::now() + patience;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Pen(file)),
                Err(fs::TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(fs::TryLockError::WouldBlock) => return Err(Error::PenHeld),
                Err(fs::TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }

    /// The commit on this branch that inscribed the change marked `mark`, if there is one.
    pub fn inscribed(&self, mark: &str) -> Result<Option<String>, Error> {
        let format = format!("--format=%H%x1f%(trailers:key={MARK},valueonly,separator=%x1e)");
        let grep = format!("--grep={mark}");
        let args = ["log", "--fixed-strings", grep.as_str(), format.as_str()];
        // a repository without a commit has no log to read
        if git(self.root(), &["rev-parse", "--verify", "--quiet", "HEAD"]).is_err() {
            return Ok(None);
        }
        let log = git(self.root(), &args)?;
        Ok(log.lines().find_map(|line| {
            let (hash, marks) = line.split_once('\x1f')?;
            let ours = marks.split('\x1e').any(|m| m.trim() == mark);
            ours.then(|| hash.to_owned())
        }))
    }

    /// What Theseus alone committed to `id` after `commit`, the first line of each message, the last
    /// first. `None`: somebody else did, or wrote there and did not commit it. So with `Some`, what
    /// the page says otherwise than Theseus wrote it is what a commit hook made of it.
    pub fn untouched(&self, commit: &str, id: &ConceptId) -> Result<Option<Vec<String>>, Error> {
        let since = format!("{commit}..HEAD");
        let since = ["log", "--format=%s", &since, "--", id.as_str()];
        let steps: Vec<String> = (git(self.root(), &since)?.lines())
            .map(str::to_owned)
            .collect();
        let verified = format!("canon: verify {id}");
        let ours = |s: &String| *s == verified || s.starts_with(WITHDRAWN);
        let left = || -> Result<bool, Error> {
            let blob = ["hash-object", "--no-filters", "--", id.as_str()];
            let name = format!("{FOUND}{}", git(self.root(), &blob)?.trim());
            Ok(git(self.root(), &["rev-parse", "--verify", "--quiet", &name]).is_ok())
        };
        let there = self.root().join(id.as_str()).is_file();
        let as_left = there && (self.is_clean(id)? || left()?);
        Ok((as_left && steps.iter().all(ours)).then_some(steps))
    }

    /// The verification of `id` was taken back, by one of the `steps` of [`Canon::untouched`].
    pub fn is_withdrawn(steps: &[String]) -> bool {
        steps.iter().any(|s| s.starts_with(WITHDRAWN))
    }

    /// A hook may change a file and leave that out of the commit. What it left of `ids` just now is
    /// known by a name in git from then on, so that [`Canon::untouched`] tells it from what
    /// somebody writes there later.
    pub fn note_left(&self, ids: &[ConceptId]) -> Result<(), Error> {
        for id in ids {
            if !self.is_clean(id)? {
                aside(self.root(), id, "")?;
            }
        }
        Ok(())
    }

    /// Whether something may change `id` on its way into a commit: a hook that runs around one, or a
    /// filter (Canon.tla `hooked`). Where nothing does, a [`Vouch`] can go in with the content.
    pub fn may_change(&self, id: &ConceptId) -> Result<bool, Error> {
        for hook in [
            "pre-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
        ] {
            let path = format!("hooks/{hook}");
            let at = git(self.root(), &["rev-parse", "--git-path", &path])?;
            if self.root().join(at.trim_end_matches('\n')).exists() {
                return Ok(true);
            }
        }
        // git ends with 1 when there is none
        let configured = ["config", "--get-regexp", r"^hook\..*\.command$"];
        if git(self.root(), &configured).is_ok_and(|hooks| !hooks.trim().is_empty()) {
            return Ok(true);
        }
        let filters = ["check-attr", "filter", "ident", "--", id.as_str()];
        let filters = git(self.root(), &filters)?;
        let none = |l: &str| l.ends_with(": unspecified") || l.ends_with(": unset");
        Ok(!filters.lines().all(none))
    }

    /// The branch that is checked out, which a commit goes to. `None`: a commit is, by itself, and
    /// what goes on top of it is on no branch.
    pub fn branch(&self) -> Option<String> {
        let branch = git(self.root(), &["symbolic-ref", "--short", "--quiet", "HEAD"]).ok()?;
        Some(branch.trim().to_owned()).filter(|b| !b.is_empty())
    }

    /// Gives a commit this long, hooks included, instead of ten minutes.
    pub fn set_commit_limit(&mut self, limit: Duration) {
        self.commit_limit = limit;
    }

    /// `id` as `commit` has it, the way git would write it to disk.
    pub fn committed(&self, commit: &str, id: &ConceptId) -> Result<String, Error> {
        git(
            self.root(),
            &["cat-file", "--filters", &format!("{commit}:./{id}")],
        )
    }

    /// Refuses if git does not have `id` as it is on disk: a commit of ours would sweep up what
    /// someone else was still writing.
    pub fn require_clean(&self, id: &ConceptId) -> Result<(), Error> {
        match self.is_clean(id)? {
            true => Ok(()),
            false => Err(Error::Dirty(id.clone())),
        }
    }

    fn is_clean(&self, id: &ConceptId) -> Result<bool, Error> {
        Ok(self.status(id, &[])?.is_empty() && self.as_committed(id)?)
    }

    /// What git says about `id`, whatever the repository is set to leave unsaid.
    fn status(&self, id: &ConceptId, more: &[&str]) -> Result<String, Error> {
        let args = ["status", "--porcelain", "--untracked-files=all"];
        git(
            self.root(),
            &[&args[..], more, &["--", id.as_str()]].concat(),
        )
    }

    /// The file of `id` says what the last commit has. `git status` cannot be asked that: it says
    /// nothing of a file that git was told to take for unchanged.
    fn as_committed(&self, id: &ConceptId) -> Result<bool, Error> {
        let path = id.as_str();
        let had = format!("HEAD:./{path}");
        let had = git(self.root(), &["rev-parse", "--verify", "--quiet", &had]).ok();
        let had = had.as_deref().map(str::trim);
        match fs::symlink_metadata(self.root().join(path)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(had.is_none()),
            // git keeps where it leads, not what is there
            Ok(there) if there.is_symlink() => return Ok(had.is_some()),
            _ => {}
        }
        // as git would take it in, or byte for byte where that is what it has
        for how in [&["hash-object"][..], &["hash-object", "--no-filters"]] {
            let is = git(self.root(), &[how, &["--", path]].concat())?;
            if had == Some(is.trim()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Canon.tla `KeepFound`: commits `id` by itself, as it stands on disk, if git does not have it
    /// so. Then whatever is written there next loses nothing of what somebody wrote by hand. The
    /// commit says that nobody approved it. A page that was only taken away comes back as git has
    /// it. `None`: git had all there is. The caller holds the pen.
    pub fn keep_found(&mut self, id: &ConceptId) -> Result<Option<String>, Error> {
        let path = id.as_str();
        let root = self.root().to_path_buf();
        if self.status(id, &["--ignored"])?.is_empty() && self.as_committed(id)? {
            return Ok(None);
        }
        if !git(&root, &["ls-files", "--", path])?.is_empty() {
            // git would go on taking it for unchanged, and leave it out of the commit
            for no in ["--no-assume-unchanged", "--no-skip-worktree"] {
                git(&root, &["update-index", no, "--", path])?;
            }
        }
        self.require_unstaged(id)?;
        let there = fs::symlink_metadata(root.join(path));
        if there.is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            git(&root, &["reset", "--quiet", "--", path])?;
            git(&root, &["checkout", "--quiet", "--", path])?;
            self.bundle = Bundle::load(&root)?;
            return Ok(None);
        }
        let message = format!(
            "canon: keep {id}\n\nIt was written by hand and not committed, and goes in here as it was found.\nNobody has approved it or vouched for it.\n"
        );
        let kept = commit_paths(&root, &[path], &message, self.commit_limit);
        if kept.is_err() {
            let _ = git(&root, &["reset", "--quiet", "--", path]);
        }
        self.bundle = Bundle::load(&root)?;
        kept.map(Some)
    }

    /// Refuses if text of `id` is in git's index alone: neither a commit nor the file has it, so
    /// writing the page would lose it.
    fn require_unstaged(&self, id: &ConceptId) -> Result<(), Error> {
        let status = self.status(id, &[])?;
        let apart = |l: &str| {
            let mut stands = l.chars();
            let (index, file) = (stands.next(), stands.next());
            !matches!(index, Some(' ' | '?' | '!' | 'D')) && file != Some(' ')
        };
        match status.lines().any(apart) {
            true => Err(Error::Staged(id.clone())),
            false => Ok(()),
        }
    }

    /// Puts `id` back to what git has, or away when git has no such file. Only for a page that
    /// Theseus wrote itself, for an inscription that never got its commit: what is on disk is lost.
    /// Somebody else's writing is for [`Canon::keep_found`]. The caller holds the pen.
    pub fn put_back(&self, id: &ConceptId) -> Result<(), Error> {
        self.require_unstaged(id)?;
        let path = id.as_str();
        git(self.root(), &["reset", "--quiet", "--", path])?;
        if git(self.root(), &["ls-files", "--", path])?.is_empty() {
            fs::remove_file(self.root().join(path))?;
        } else {
            git(self.root(), &["checkout", "--quiet", "--", path])?;
        }
        Ok(())
    }

    /// Canon.tla `PutBack`: makes `id` read again as the sovereign decided it in `record`, whatever
    /// somebody wrote there since, and commits that. `decided` is what they approved and `at` when,
    /// so it says that they verified it, as it did. `mark` goes into the commit, as in
    /// [`Canon::inscribe_marked`]. What git does not have is not written over: that is for
    /// [`Canon::keep_found`] first. The caller has their pick, and holds the pen.
    pub fn put_right(
        &mut self,
        id: &ConceptId,
        decided: &str,
        at: &str,
        record: &str,
        mark: Option<&str>,
    ) -> Result<String, Error> {
        let current = Bundle::load(self.root())?;
        let by = Verifier::Human("owner".into());
        let text = with_verification(decided, &by, at, true);
        let page = Concept::parse(id, &text);
        let title = page.and_then(|c| c.title.as_deref().map(one_line));
        let entry = Entry {
            verb: "Restoration",
            target: id,
            title: title.as_deref().unwrap_or(id.as_str()),
            note: &format!(" — it reads again as decided in {record}"),
        };
        let writes = vec![(id.clone(), text), log_write(&current, &entry)];
        for (id, _) in &writes {
            self.require_clean(id)?;
        }
        let mark = mark.map_or_else(String::new, |m| format!("\n{MARK}: {m}\n"));
        let message =
            format!("canon: restore {id}\n\nIt reads again as decided in {record}.\n{mark}");
        // a page that cannot be read goes out of the way first, and comes back if this fails
        let path = self.root().join(id.as_str());
        let broken = current.contains_file(id.as_str()) && current.markdown(id.as_str()).is_none();
        if !broken {
            return self.write_and_commit(&current, writes, &message);
        }
        let was = files::read(&path)?;
        fs::remove_file(&path)?;
        let written = Bundle::load(self.root())
            .map_err(Error::from)
            .and_then(|now| self.write_and_commit(&now, writes, &message));
        if written.is_err() {
            files::write(&path, was)?;
            self.bundle = Bundle::load(self.root())?;
        }
        written
    }

    /// Writes `writes`, then commits them together. On failure the files this call wrote go back
    /// to how they were, so no change sits on disk without its commit. What somebody wrote there
    /// meanwhile is kept in git, and the error says where.
    fn write_and_commit(
        &mut self,
        current: &Bundle,
        writes: Vec<(ConceptId, String)>,
        message: &str,
    ) -> Result<String, Error> {
        let root = self.root().to_path_buf();
        // what cannot be read cannot be put back either: it is never written over
        let lost = |id: &ConceptId| {
            current.contains_file(id.as_str()) && current.markdown(id.as_str()).is_none()
        };
        if let Some((id, _)) = writes.iter().find(|(id, _)| lost(id)) {
            let why = current.unreadable().find(|(at, _)| *at == id);
            return Err(Error::Invalid(vec![Diagnostic::BadFrontmatter {
                id: id.clone(),
                error: why.map_or_else(
                    || Phrase::of(|l| l.canon.cannot_read),
                    |(_, why)| why.clone(),
                ),
            }]));
        }
        let mut written = Vec::new();
        let limit = self.commit_limit;
        let mut result = commit(&root, current, &writes, &mut written, message, limit);
        if result.is_err() && !written.is_empty() {
            for (id, text) in &written {
                let path = root.join(id.as_str());
                match aside(&root, id, text) {
                    Ok(None) => {}
                    Ok(Some(blob)) => {
                        let id = (*id).clone();
                        result = result.map_err(|why| Error::Meanwhile {
                            id,
                            blob,
                            why: Box::new(why),
                        });
                    }
                    // it stays where it is, then
                    Err(_) => continue,
                }
                let _ = match current.markdown(id.as_str()) {
                    Some(old) => write_atomic(&path, old),
                    None => fs::remove_file(&path),
                };
            }
            let paths: Vec<&str> = written.iter().map(|(id, _)| id.as_str()).collect();
            let _ = git(&root, &[&["reset", "--quiet", "--"][..], &paths].concat());
        }
        self.bundle = Bundle::load(&root)?;
        result
    }
}

/// The same text: git may give every line the ending this machine uses.
fn same(a: &str, b: &str) -> bool {
    a.replace("\r\n", "\n") == b.replace("\r\n", "\n")
}

fn unappendable(id: &ConceptId) -> Error {
    Error::Invalid(vec![Diagnostic::BadFrontmatter {
        id: id.clone(),
        error: Phrase::of(|l| l.canon.no_form),
    }])
}

/// The commit message of a verification.
fn verified_by(id: &ConceptId, by: &Verifier) -> String {
    format!("canon: verify {id}\n\nVerified-by: {by}\n")
}

/// One line in `log.md`: `- {verb}: [{title}](path to target){note}`.
struct Entry<'a> {
    verb: &'a str,
    target: &'a ConceptId,
    title: &'a str,
    note: &'a str,
}

/// How the message of a commit begins that takes verifications back.
const WITHDRAWN: &str = "canon: withdraw the verification of ";

/// The names of what was found on a page and is in no commit.
const FOUND: &str = "refs/theseus/found/";

/// The trailer that names a page which its `Verified-by` is about, in a commit that wrote it too.
const VERIFIED: &str = "Verified";

/// The trailer that carries an inscription's mark.
const MARK: &str = "Inscription";

/// The `log.md` a change to `entry.target` is told in, with `entry` added.
fn log_write(current: &Bundle, entry: &Entry<'_>) -> (ConceptId, String) {
    let log = log_for(current, entry.target);
    let line = format!(
        "- {}: [{}]({}){}",
        entry.verb,
        label(entry.title),
        entry.target.relative_from(&log),
        entry.note
    );
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let text = with_log_entry(current.markdown(log.as_str()), &today, &line);
    (log, text)
}

/// Puts what is in the file `id` into git under a name of its own, unless it is `ours`: a hook may
/// run for minutes, and whoever wrote there in that time did it over our text. The object it is.
fn aside(root: &Path, id: &ConceptId, ours: &str) -> Result<Option<String>, Error> {
    match files::read(root.join(id.as_str())) {
        Ok(found) if found == ours.as_bytes() => return Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        found => found?,
    };
    let args = ["hash-object", "-w", "--no-filters", "--", id.as_str()];
    let blob = git(root, &args)?.trim().to_owned();
    // without a name git would throw it away one day
    let name = format!("{FOUND}{blob}");
    git(root, &["update-ref", &name, &blob])?;
    Ok(Some(blob))
}

/// Writes each file, then commits them all. A file `current` does not have is created only if it
/// is still absent, so a concurrent writer that got there first fails this call with
/// [`Error::Exists`] instead of being overwritten, and one that wrote over a file with
/// [`Error::Conflict`]. `written` collects what this call changed on disk, for the caller to undo
/// on failure.
fn commit<'a>(
    root: &Path,
    current: &Bundle,
    writes: &'a [(ConceptId, String)],
    written: &mut Vec<&'a (ConceptId, String)>,
    message: &str,
    limit: Duration,
) -> Result<String, Error> {
    for write in writes {
        let (id, text) = write;
        let path = root.join(id.as_str());
        if let Some(known) = current.markdown(id.as_str()) {
            if files::read(&path)? != known.as_bytes() {
                return Err(Error::Conflict(id.clone()));
            }
            write_atomic(&path, text)?;
        } else if let Err(e) = write_new(&path, text) {
            return Err(if e.kind() == io::ErrorKind::AlreadyExists {
                Error::Exists(id.clone())
            } else {
                e.into()
            });
        }
        written.push(write);
    }
    let paths: Vec<&str> = writes.iter().map(|(id, _)| id.as_str()).collect();
    commit_paths(root, &paths, message, limit)
}

/// Commits these files as they are, and nothing else.
fn commit_paths(
    root: &Path,
    paths: &[&str],
    message: &str,
    limit: Duration,
) -> Result<String, Error> {
    git(root, &[&["add", "--"][..], paths].concat())?;
    let args = [&["commit", "--quiet", "-m", message, "--"][..], paths].concat();
    let head = || git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).ok();
    let before = head();
    if let Err(e) = git_within(root, &args, limit) {
        // it may have been stopped after the commit, in a hook that runs then
        let ours =
            git(root, &["log", "-1", "--format=%B"]).is_ok_and(|m| m.trim() == message.trim());
        return match head().filter(|now| ours && Some(now) != before.as_ref()) {
            Some(now) => {
                settle_index(root, paths, before.as_deref());
                Ok(now.trim().to_owned())
            }
            None => Err(e),
        };
    }
    let commit = git(root, &["rev-parse", "HEAD"])?.trim().to_owned();
    settle_index(root, paths, before.as_deref());
    Ok(commit)
}

/// A commit of some files runs its hooks on an index of its own. What a hook changes and adds there
/// is in the commit, and git's index keeps the text from before: the next commit somebody makes
/// would undo it. So git's index takes these files from the commit, and any other that a hook put
/// into it, unless somebody has staged something else there since `before`.
fn settle_index(root: &Path, paths: &[&str], before: Option<&str>) {
    let mut stale: Vec<String> = paths.iter().map(|p| (*p).to_owned()).collect();
    if let Some(before) = before.map(str::trim) {
        let of = ["diff", "--name-only", "--no-renames", "-z", before, "HEAD"];
        let others = git(root, &of).unwrap_or_default();
        let others = others.split('\0').filter(|p| !p.is_empty());
        // `paths` count as staged: this put them there
        let others = others.map(|p| format!(":(top,literal){p}")).filter(|p| {
            let is = ["diff", "--cached", "--quiet", before, "--", p];
            git(root, &is).is_ok()
        });
        stale.extend(others);
    }
    let args = ["reset", "--quiet", "--"].into_iter();
    let args: Vec<&str> = args.chain(stale.iter().map(String::as_str)).collect();
    let _ = git(root, &args);
}

/// Canon.tla `author[c]` and `verifiedBy[c]` for the committed content of a file.
struct Provenance {
    /// `Proposed-by` of the commit that last changed the content; none if a hand made it.
    author: Option<Author>,
    /// `Verified-by` of that commit, where it names this page, and of each verification committed
    /// since. Earlier ones are void.
    verified_by: Vec<Verifier>,
}

/// Reads [`Provenance`] from commit trailers, newest commit first. Git takes trailers only from a
/// message's last paragraph, so a rationale cannot pass for one.
fn provenance(root: &Path, id: &ConceptId) -> Result<Provenance, Error> {
    const SPLIT: &str = "valueonly,separator=%x1f";
    let format = format!(
        "--format=%(trailers:key=Verified-by,{SPLIT})%x1d%(trailers:key={VERIFIED},{SPLIT})%x1d%(trailers:key=Proposed-by,valueonly)%x1e"
    );
    let log = git(root, &["log", &format, "--", id.as_str()])?;
    let mut found = Provenance {
        author: None,
        verified_by: Vec::new(),
    };
    for commit in log.split('\x1e') {
        let mut parts = commit.trim_start_matches('\n').split('\x1d');
        let (Some(by), Some(pages), Some(proposer)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let verification = proposer.trim().is_empty() && !by.is_empty();
        if verification || pages.split('\x1f').any(|p| p.trim() == id.as_str()) {
            let by = by.split('\x1f').filter_map(|v| v.trim().parse().ok());
            found.verified_by.extend(by);
        }
        if !verification {
            found.author = [Author::Crew, Author::Captain, Author::Human]
                .into_iter()
                .find(|a| a.to_string() == proposer.trim());
            break;
        }
    }
    Ok(found)
}

fn index(id: ProposalId) -> usize {
    id.0 as usize - 1
}

/// Canon.tla `Valid(op, c)` plus what the files themselves demand: the result parses, is a
/// draft, and adds no new diagnostic to the bundle.
fn check(bundle: &Bundle, change: &Change) -> Result<Candidate, Error> {
    let target = change.target();
    if !target.as_str().ends_with(".md") {
        return Err(Error::NotMarkdown(target.clone()));
    }
    let before = bundle.read(target.as_str());
    let text = match change {
        Change::Create { text, .. } if !bundle.contains_file(target.as_str()) => text.clone(),
        Change::Create { .. } => return Err(Error::Exists(target.clone())),
        Change::Update { text, .. } => {
            live(before, target)?;
            text.clone()
        }
        Change::Deprecate { superseded_by, .. } => {
            deprecated(live(before, target)?.text(), target, superseded_by)
        }
    };
    let after = bundle.with(target, text);
    new_diagnostics(bundle, &after)?;
    let page = after
        .read(target.as_str())
        .ok_or_else(|| Error::NotDraft(target.clone()))?;
    if !matches!(change, Change::Deprecate { .. }) && page.status != Some(Status::Draft) {
        return Err(Error::NotDraft(target.clone()));
    }
    Ok(Candidate {
        title: page.title.clone().unwrap_or_else(|| target.to_string()),
        sovereign: page.is_sovereign() || before.is_some_and(|c| c.is_sovereign()),
        way: page.is_way() || before.is_some_and(|c| c.is_way()),
        text: page.text().to_owned(),
    })
}

/// A concept that may still change: it exists, is not deprecated, and is not a sealed logbook.
fn live<'a>(concept: Option<&'a Concept>, id: &ConceptId) -> Result<&'a Concept, Error> {
    let c = concept.ok_or_else(|| Error::Missing(id.clone()))?;
    if c.status == Some(Status::Deprecated) {
        return Err(Error::Deprecated(id.clone()));
    }
    if c.is_type("Logbook") {
        return Err(Error::Sealed(id.clone()));
    }
    Ok(c)
}

fn new_diagnostics(before: &Bundle, after: &Bundle) -> Result<(), Error> {
    let old = before.diagnostics();
    let new: Vec<Diagnostic> = after
        .diagnostics()
        .into_iter()
        .filter(|d| !old.contains(d))
        .collect();
    if new.is_empty() {
        Ok(())
    } else {
        Err(Error::Invalid(new))
    }
}

/// Sets `status: deprecated` and `superseded_by` in the frontmatter and leaves every other
/// line as written, so the commit diff shows only the deprecation.
fn deprecated(text: &str, id: &ConceptId, successor: &ConceptId) -> String {
    let mut front = Front::new(text);
    front.set("status", vec!["status: deprecated".into()], None);
    front.set(
        "superseded_by",
        vec![format!("superseded_by: {}", successor.relative_from(id))],
        Some("status"),
    );
    front.text()
}

/// The page of Goal `id` with `theseus.state` set to `state`, every other line as written. New
/// content is unverified, so it is a draft again. `None`: there is no such Goal, or its
/// frontmatter is written in a way that cannot be changed line by line.
pub fn goal_in_state(bundle: &Bundle, id: &ConceptId, state: &str) -> Option<String> {
    let goal = bundle.read(id.as_str()).filter(|c| c.is_type("Goal"))?;
    let mut front = Front::new(goal.text());
    front.set("status", vec!["status: draft".into()], Some("title"));
    let line = |indent: &str| format!("{indent}state: {state}");
    let lines = match front.field("theseus") {
        None => vec!["theseus:".into(), line("  ")],
        Some(range) => {
            let mut lines = front.lines[range].to_vec();
            let indent = |l: &str| l[..l.len() - l.trim_start().len()].to_owned();
            let children = |l: &&String| !l.trim().is_empty() && !l.trim_start().starts_with('#');
            let own = lines[1..]
                .iter()
                .find(children)
                .map_or("  ".into(), |l| indent(l));
            let at = |key: &str| {
                lines
                    .iter()
                    .position(|l| l.starts_with(&format!("{own}{key}:")))
            };
            let after = at("horizon").unwrap_or(0) + 1;
            match at("state") {
                Some(i) => lines[i] = line(&own),
                None => lines.insert(after, line(&own)),
            }
            lines
        }
    };
    front.set("theseus", lines, None);
    let text = front.text();
    // read back: nothing but the state and the draft may have changed
    let after = bundle.with(id, text.clone());
    let read = after.read(id.as_str())?;
    let same = read.title == goal.title
        && read.horizon == goal.horizon
        && read.relations == goal.relations
        && read.body() == goal.body();
    (same && read.state.as_deref() == Some(state)).then_some(text)
}

/// Appends `{by, at}` to `verified`, and sets `status: stable` if `promote`, leaving every other
/// line as written. A block list grows by one item at its own indent, a one-line flow list by one
/// element, and a missing field is added after `status`.
fn with_verification(text: &str, by: &Verifier, at: &str, promote: bool) -> String {
    let item = format!("{{by: \"{by}\", at: \"{at}\"}}");
    let mut front = Front::new(text);
    if promote {
        front.set("status", vec!["status: stable".into()], None);
    }
    let lines = match front.field("verified") {
        None => vec!["verified:".into(), format!("  - {item}")],
        Some(range) => {
            let mut lines = front.lines[range].to_vec();
            let value = lines[0]["verified:".len()..].trim();
            if value.is_empty() {
                let indent = lines
                    .get(1)
                    .map_or("  ", |l| &l[..l.len() - l.trim_start().len()])
                    .to_owned();
                lines.push(format!("{indent}- {item}"));
            } else if let Some(open) = value.strip_suffix(']') {
                let sep = if open.trim_end().ends_with('[') {
                    ""
                } else {
                    ", "
                };
                lines[0] = format!("verified: {open}{sep}{item}]");
            }
            lines
        }
    };
    front.set("verified", lines, Some("status"));
    front.text()
}

/// A file's frontmatter as lines, edited so that every line not set stays as written.
pub(crate) struct Front {
    pub(crate) lines: Vec<String>,
    /// The index of the closing `---`.
    close: usize,
    newline: bool,
}

impl Front {
    pub(crate) fn new(text: &str) -> Self {
        let lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let close = lines
            .iter()
            .skip(1)
            .position(|l| l.trim_end() == "---")
            .map_or(lines.len(), |at| at + 1);
        Self {
            lines,
            close,
            newline: text.ends_with('\n'),
        }
    }

    /// The lines of top-level `key`: its own line and the indented or `- ` lines under it.
    pub(crate) fn field(&self, key: &str) -> Option<Range<usize>> {
        let is_key = |line: &str| {
            line.strip_prefix(key)
                .is_some_and(|rest| rest.starts_with(':'))
        };
        let start = (1..self.close).find(|&i| is_key(&self.lines[i]))?;
        let is_top = |line: &str| line.starts_with(|c: char| !c.is_whitespace() && c != '-');
        let mut end = (start + 1..self.close)
            .find(|&i| is_top(&self.lines[i]))
            .unwrap_or(self.close);
        while end > start + 1 && self.lines[end - 1].trim().is_empty() {
            end -= 1;
        }
        Some(start..end)
    }

    /// Replaces `key`'s lines with `new`. A missing `key` goes after the field `after`, or at the
    /// end of the frontmatter.
    pub(crate) fn set(&mut self, key: &str, new: Vec<String>, after: Option<&str>) {
        let range = self.field(key).unwrap_or_else(|| {
            let at = after
                .and_then(|after| self.field(after))
                .map_or(self.close, |r| r.end);
            at..at
        });
        self.close = self.close - range.len() + new.len();
        self.lines.splice(range, new);
    }

    fn text(self) -> String {
        let mut out = self.lines.join("\n");
        if self.newline {
            out.push('\n');
        }
        out
    }
}

/// A new concept's line in its directory's `index.md`, in the form the index already uses,
/// `- [name](name) — title`, after the last entry. `None` when the directory has no `index.md` or
/// it already links the file.
fn index_entry(bundle: &Bundle, target: &ConceptId, title: &str) -> Option<(ConceptId, String)> {
    let dir = target.dir();
    let index = if dir.is_empty() {
        "index.md".to_owned()
    } else {
        format!("{dir}/index.md")
    };
    let index = ConceptId::new(&index).expect("a directory of a valid id joins to a valid id");
    let text = bundle.markdown(index.as_str())?;
    let name = target.file_name();
    if text.contains(&format!("]({name})")) {
        return None;
    }
    let mut lines: Vec<&str> = text.lines().collect();
    let body = match lines.first() {
        Some(&"---") => lines
            .iter()
            .skip(1)
            .position(|l| l.trim_end() == "---")
            .map_or(lines.len(), |at| at + 2),
        _ => 0,
    };
    let entry = format!("- [{name}]({name}) — {}", label(&one_line(title)));
    match (body..lines.len())
        .rev()
        .find(|&i| lines[i].starts_with("- "))
    {
        Some(last) => {
            let continues = |line: &str| line.starts_with([' ', '\t']) && !line.trim().is_empty();
            let end = (last + 1..lines.len())
                .find(|&i| !continues(lines[i]))
                .unwrap_or(lines.len());
            lines.insert(end, &entry);
        }
        None => {
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            lines.extend(["", entry.as_str()]);
        }
    }
    Some((index, lines.join("\n") + "\n"))
}

/// A title as the text of a link: a link inside it would be one of its own.
fn label(title: &str) -> String {
    title.replace("](", "]\\(")
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Charter article 3: a change is logged in its directory's `log.md`, the nearest one above the
/// target, or the bundle root's.
fn log_for(bundle: &Bundle, target: &ConceptId) -> ConceptId {
    let mut dir = target.dir();
    loop {
        let log = if dir.is_empty() {
            "log.md".to_owned()
        } else {
            format!("{dir}/log.md")
        };
        if dir.is_empty() || bundle.contains_file(&log) {
            return ConceptId::new(&log).expect("a directory of a valid id joins to a valid id");
        }
        dir = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
}

/// The log keeps one `## YYYY-MM-DD` section per day, newest day first and newest entry first.
fn with_log_entry(log: Option<&str>, day: &str, entry: &str) -> String {
    let header = format!("## {day}");
    let mut lines: Vec<&str> = log.unwrap_or("# Log").lines().collect();
    if let Some(at) = lines.iter().position(|l| l.trim_end() == header) {
        let first = (at + 1..lines.len())
            .find(|&i| !lines[i].trim().is_empty())
            .unwrap_or(lines.len());
        lines.splice(first..first, [entry, ""]);
    } else if let Some(first) = lines.iter().position(|l| l.starts_with("## ")) {
        lines.splice(first..first, [header.as_str(), "", entry, ""]);
    } else {
        lines.extend(["", header.as_str(), "", entry]);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    lines.join("\n") + "\n"
}

/// Replaces `path` with `text` in one step: a reader sees the old file or the new one, never half.
fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let tmp = staged(path, text)?;
    let renamed = fs::rename(&tmp, path);
    if renamed.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    renamed
}

/// Creates `path` with `text` in one step, only if nothing is there: unlike a rename, a hard link
/// fails with `AlreadyExists` rather than replace what another writer put there first.
fn write_new(path: &Path, text: &str) -> io::Result<()> {
    let tmp = staged(path, text)?;
    let linked = fs::hard_link(&tmp, path);
    let _ = fs::remove_file(&tmp);
    linked
}

/// Writes `text` to a synced temporary file beside `path`, named for this call alone.
fn staged(path: &Path, text: &str) -> io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().expect("a bundle file has a parent directory");
    fs::create_dir_all(dir)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("canon");
    let tmp = dir.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    match files::write(&tmp, text).and_then(|()| files::open(&tmp)?.sync_all()) {
        Ok(()) => Ok(tmp),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_entries_go_newest_first_under_today() {
        let log = "# Log\n\n## 2026-12-19\n\n- old\n";
        assert_eq!(
            with_log_entry(Some(log), "2026-12-19", "- new"),
            "# Log\n\n## 2026-12-19\n\n- new\n\n- old\n"
        );
        assert_eq!(
            with_log_entry(Some(log), "2026-12-20", "- new"),
            "# Log\n\n## 2026-12-20\n\n- new\n\n## 2026-12-19\n\n- old\n"
        );
        assert_eq!(
            with_log_entry(Some("# Log\n"), "2026-12-20", "- new"),
            "# Log\n\n## 2026-12-20\n\n- new\n"
        );
        assert_eq!(
            with_log_entry(None, "2026-12-20", "- new"),
            "# Log\n\n## 2026-12-20\n\n- new\n"
        );
    }

    #[test]
    fn deprecation_touches_only_status_and_superseded_by() {
        let text = "---\ntype: Decision\nstatus: stable\ntitle: A\n---\n\nbody\n";
        let id = ConceptId::new("decisions/a.md").unwrap();
        let to = ConceptId::new("decisions/b.md").unwrap();
        assert_eq!(
            deprecated(text, &id, &to),
            "---\ntype: Decision\nstatus: deprecated\nsuperseded_by: b.md\ntitle: A\n---\n\nbody\n"
        );
    }
}
