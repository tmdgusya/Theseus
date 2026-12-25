//! A change to the World as the Deck shows it: a card among what needs you, and a pane with where
//! it came from and what it does, line by line. What comes is bright, what goes is dim: red stays
//! for what stands in the way.

use theseus_canon::{Change, DiffLine};
use theseus_ledger::{Base, Inscription, Proposal, ProposalId, Verdict};

use super::*;
use crate::proposals::{change, choices};

/// Most rows a card takes: the pane has the whole of it.
const CARD: usize = 3;
/// Below this width a change is not read beside the cards but on a page of its own.
const BESIDE: u16 = 90;

/// Drops rows above the selected card until the choices under it are among the first `h`: nobody
/// picks what is not on screen.
pub(super) fn keep_choices(rows: &mut Vec<Row>, h: usize) {
    let first = rows.iter().position(|(_, here)| *here);
    let last = rows.iter().rposition(|(_, here)| *here);
    if let (Some(first), Some(last)) = (first, last) {
        rows.drain(..(last + 2).saturating_sub(h).min(first));
    }
}

/// The `title:` a file's frontmatter gives it.
fn title_of(text: &str) -> Option<&str> {
    let title = text
        .lines()
        .skip(1)
        .take_while(|l| l.trim_end() != "---")
        .find_map(|l| l.strip_prefix("title:"))?;
    Some(title.trim().trim_matches(['"', '\''])).filter(|t| !t.is_empty())
}

impl Tui {
    /// `Add Pears`, `Change Be tidy`, `Retire Old rule`.
    fn proposal_title(&self, p: &Proposal) -> String {
        let known = self.bundle.read(&p.target).map(why::title);
        let (verb, title) = match p.op() {
            "create" => ("Add", p.change["text"].as_str().and_then(title_of)),
            "deprecate" => ("Retire", known),
            _ => ("Change", known),
        };
        format!("{verb} {}", title.unwrap_or(&p.target))
    }

    /// The conversation's one line about the changes that wait, `p` the first.
    pub(super) fn proposals_line(&self, p: &Proposal) -> String {
        let more = match self.snap.proposals.len() - 1 {
            0 => String::new(),
            1 => " (and 1 more change waits)".into(),
            n => format!(" (and {n} more changes wait)"),
        };
        let what = if p.decision.is_some() {
            "Approved, but not in the World yet"
        } else {
            "A change to the World waits for you"
        };
        format!("{what}: {}{more}", self.proposal_title(p))
    }

    pub(super) fn proposal_cards(
        &self,
        rows: &mut Vec<Row>,
        sel: Option<DeckKey>,
        w: usize,
        s: Sty,
    ) {
        for p in &self.snap.proposals {
            let here = sel == Some(DeckKey::Proposal(p.id));
            let gutter = self
                .mark(Fresh::Proposal(p.id))
                .map_or_else(|| " ".to_owned(), String::from);
            let whose = if p.sovereign { "Sovereign · " } else { "" };
            let text = format!("{whose}{}: {}", self.proposal_title(p), p.rationale);
            let mut lines = wrap(&text, w.saturating_sub(3));
            let most = if self.proposals.page.get() {
                CARD - 1
            } else {
                CARD
            };
            if lines.len() > most {
                lines.truncate(most);
                let last = lines.pop().unwrap_or_default();
                lines.push(fit(&format!("{last} …"), w.saturating_sub(3)));
            }
            for (k, text) in lines.into_iter().enumerate() {
                let mut line = if k == 0 {
                    vec![span(gutter.clone(), s.base), span("⚑ ", s.red)]
                } else {
                    vec![span("   ", s.base)]
                };
                line.push(span(text, s.base));
                rows.push((Line::from(line), here));
            }
            if here {
                rows.push((self.proposal_choices(p, s), false));
            }
        }
    }

    /// What became of the changes decided on this Deck.
    pub(super) fn proposal_receipts(&self, w: usize, s: Sty) -> Vec<Row> {
        let read = |id: &ProposalId| {
            let conn = self.reader.conn()?;
            theseus_ledger::proposal(conn, *id).ok().flatten()
        };
        let mut rows = Vec::new();
        for p in self.proposals.decided.iter().filter_map(read) {
            let title = self.proposal_title(&p);
            let rejected = p
                .decision
                .as_ref()
                .is_some_and(|d| d.verdict == Verdict::Rejected);
            let (glyph, text) = match &p.inscription {
                _ if rejected => ("✓", format!("rejected · {title}")),
                Some((Inscription::Applied { commit }, _)) => {
                    let commit = commit.get(..10).unwrap_or(commit);
                    ("✓", format!("in the World, commit {commit} · {title}"))
                }
                Some((Inscription::Refused(why), _)) => {
                    ("✗", format!("not applied: {why} · {title}"))
                }
                _ => continue,
            };
            for (k, part) in wrap(&text, w.saturating_sub(3)).into_iter().enumerate() {
                let lead = if k == 0 {
                    format!(" {glyph} ")
                } else {
                    "   ".into()
                };
                rows.push((
                    Line::from(vec![span(lead, s.dim), span(part, s.dim)]),
                    false,
                ));
            }
        }
        rows
    }

    /// On a narrow screen an opened proposal takes the whole view, its choices on the last row.
    /// Whether this one did.
    pub(super) fn proposal_page(
        &self,
        buf: &mut Buffer,
        area: Rect,
        sel: Option<DeckKey>,
        s: Sty,
    ) -> bool {
        let narrow = area.width < BESIDE;
        self.proposals.page.set(narrow);
        let open = match sel {
            Some(DeckKey::Proposal(id)) => self.proposal(id),
            _ => None,
        };
        let Some(p) = open.filter(|p| narrow && self.proposals.open == Some(p.id)) else {
            return false;
        };
        if area.width < 4 || area.height < 2 {
            return false;
        }
        let page = Rect {
            x: area.x + 1,
            width: area.width - 2,
            height: area.height - 1,
            ..area
        };
        self.proposal_pane(buf, page, p.id, s);
        put(buf, area, area.height - 1, &self.proposal_choices(p, s));
        true
    }

    fn proposal_choices(&self, p: &Proposal, s: Sty) -> Line<'static> {
        let choices = choices(p);
        let mut line = vec![span("  ", s.base)];
        for (i, word) in choices.iter().enumerate() {
            let style = if i == self.answer.min(choices.len() - 1) {
                self.cursor(s)
            } else {
                s.dim
            };
            line.push(span(format!(" {word} "), style));
        }
        Line::from(line)
    }

    /// Who proposed it and why, then the change itself, scrolled with PgUp and PgDn.
    pub(super) fn proposal_pane(&self, buf: &mut Buffer, area: Rect, id: ProposalId, s: Sty) {
        let Some(p) = self.proposal(id) else { return };
        let w = usize::from(area.width);
        let mut out = self.proposal_head(p, w, s);
        out.push(Line::default());
        out.extend(self.proposal_diff(p, w, s));
        let height = usize::from(area.height);
        // what does not fit is told on a row of its own, never over the text
        let h = if out.len() > height {
            height.saturating_sub(1)
        } else {
            height
        };
        self.proposals.rows.set((out.len(), h));
        let last = out.len().saturating_sub(h);
        let at = self.proposals.scroll.min(last);
        for (y, line) in out.iter().skip(at).take(h).enumerate() {
            put(buf, area, y as u16, line);
        }
        if h < height {
            let (more, key) = match last - at {
                0 => (" ↑ all read · ".to_owned(), "PgUp "),
                n => (format!(" ↓ {n} more · "), "PgDn "),
            };
            let more = Line::from(vec![span(more, s.dim), span(key, s.bold)]);
            let mw = (more.width() as u16).min(area.width);
            let x = area.x + area.width - mw;
            buf.set_line(x, area.y + area.height - 1, &more, mw);
        }
    }

    fn proposal_head(&self, p: &Proposal, w: usize, s: Sty) -> Vec<Line<'static>> {
        let mut out = Vec::new();
        let mut say = |text: &str, style: Style| {
            let lines = wrap(text, w).into_iter();
            out.extend(lines.map(|l| Line::from(span(l, style))));
        };
        say(&self.proposal_title(p), s.bold);
        say(&p.target, s.dim);
        if let Some(Change::Deprecate { superseded_by, .. }) = change(p) {
            say(&format!("replaced by {superseded_by}"), s.dim);
        }
        if p.sovereign {
            say(
                "Sovereign: this is what the World stands on, and only you can change it",
                s.bold,
            );
        }
        say("", s.base);
        say(&p.rationale, s.base);
        say("", s.base);
        let role = self.snap.execs.iter().find(|e| e.id == p.execution);
        let role = role.map_or("a crew", |e| e.role.as_str());
        say(&format!("{} · proposed by {role}", p.id), s.dim);
        let task = self.snap.exec_task.get(&p.execution);
        if let Some(t) = task.and_then(|t| self.snap.task(*t)) {
            say(&format!("for {} · {}", t.title, t.id), s.dim);
        }
        if let Some((Inscription::Failed(why), _)) = &p.inscription {
            say(
                &format!("✗ Approved, but not in the World yet: {why}"),
                s.red,
            );
        }
        if p.baseless() {
            say(
                "It is from before Theseus kept the text a change was made against, so nobody can tell whether the file changed since. It can only be rejected; have it proposed again.",
                s.bold,
            );
        } else if self.is_stale(p) {
            say(
                "The file changed after this was proposed, so approving it will be refused. Reject it, and ask for it again.",
                s.bold,
            );
        }
        let open = self.proposals.open == Some(p.id);
        let fold = if open { "▾" } else { "▸" };
        let calls = format!("{fold} why it was proposed · {}#{}", p.execution, p.seq);
        say(&calls, s.dim);
        if open {
            let cite = Cite::Ref(Ref::Proposal(p.id));
            let chain = why::chain(self.reader.conn(), &self.bundle, &cite);
            // the proposal's own lines are above; the chain starts where it was proposed
            let from = chain.iter().position(|l| l.mark == Mark::Hop).unwrap_or(0);
            out.extend(why_rows(&chain[from..], "", w, s));
        }
        out
    }

    fn proposal_diff(&self, p: &Proposal, w: usize, s: Sty) -> Vec<Line<'static>> {
        let Some(change) = change(p) else {
            return vec![Line::from(span("the change cannot be read", s.red))];
        };
        // without a base, the file as it is now is the nearest thing to compare with
        let base = match &p.base {
            Base::Text(text) => text.as_str(),
            Base::Absent => "",
            Base::Unknown => self.bundle.markdown(&p.target).unwrap_or(""),
        };
        let after = change.after(base);
        let lines = theseus_canon::diff(base, &after);
        let count = |f: fn(&DiffLine<'_>) -> bool| lines.iter().filter(|l| f(l)).count();
        let come = count(|l| matches!(l, DiffLine::New(_)));
        let go = count(|l| matches!(l, DiffLine::Gone(_)));
        let whole = if base.is_empty() {
            " · a new file"
        } else {
            ""
        };
        let mut out = vec![Line::from(vec![
            span("What changes ", s.bold),
            span(format!("+{come} -{go}{whole}"), s.dim),
        ])];
        for line in lines {
            let (mark, text, style) = match line {
                DiffLine::Same(l) => ("  ", l.to_owned(), s.dim),
                DiffLine::New(l) => ("+ ", l.to_owned(), s.base),
                DiffLine::Gone(l) => (
                    "- ",
                    l.to_owned(),
                    s.dim.add_modifier(Modifier::CROSSED_OUT),
                ),
                DiffLine::Skip(n) => ("  ", format!("⋯ {n} lines as they were"), s.dim),
            };
            for (k, part) in wrap(&text, w.saturating_sub(2)).into_iter().enumerate() {
                let lead = if k == 0 { mark } else { "  " };
                let lead_style = if mark == "+ " { s.bold } else { s.dim };
                out.push(Line::from(vec![span(lead, lead_style), span(part, style)]));
            }
        }
        out
    }

    pub(super) fn proposal_keys(&self, id: ProposalId) -> Vec<(String, String)> {
        let Some(p) = self.proposal(id) else {
            return Vec::new();
        };
        let choices = choices(p);
        let enter = match choices[self.answer.min(choices.len() - 1)] {
            "why" if self.proposals.open == Some(id) => "fold",
            "why" if self.proposals.page.get() => "read it",
            word => word,
        };
        let mut out = pairs(&[("↑↓", "move"), ("←→", "choose"), ("Enter", enter)]);
        let (rows, height) = self.proposals.rows.get();
        if rows > height {
            out.extend(pairs(&[("PgUp PgDn", "read")]));
        }
        out
    }
}
