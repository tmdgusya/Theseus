//! A change to the World as the Deck shows it: a card among what needs you, and a pane with where
//! it came from and what it does, line by line. What comes is bright, what goes is dim: red stays
//! for what stands in the way.

use theseus_canon::{Change, DiffLine};
use theseus_ledger::{ALTERED, Base, Inscription, Proposal, ProposalId, Ref, Verdict, revealed};

use super::chat::{Said, bare};
use super::*;
use crate::app::Choice;
use crate::proposals::{Pick, change};
use crate::reader::Entry;

/// Most rows a card takes: the pane has the whole of it.
const CARD: usize = 3;
/// Below this width a change is not read beside the cards but on a page of its own.
const BESIDE: u16 = 90;

impl Tui {
    /// `Add Pears`, `Change Be tidy`, `Retire Old rule`.
    fn proposal_title(&self, p: &Proposal) -> String {
        let known = self.bundle.read(&p.target).map(why::title);
        let (verb, title) = match p.op() {
            "create" => ("Add", p.title()),
            "deprecate" => ("Retire", known),
            _ => ("Change", known),
        };
        format!("{verb} {}", title.unwrap_or(&p.target))
    }

    /// What the box calls the change it is about.
    pub(super) fn change_name(&self, id: ProposalId) -> String {
        self.proposal(id)
            .map_or_else(|| id.to_string(), |p| self.proposal_title(p))
    }

    /// The conversation's card for the changes that wait, `p` the first. It is decided where it can
    /// be read, not here.
    pub(super) fn change_card(&self, out: &mut Vec<Said>, p: &Proposal, w: usize, s: Sty) {
        let mut known = vec![p.rationale.clone()];
        if self.writing(p.id) {
            known.push("You approved it. It is being written into the World".into());
        } else if p.decision.is_some() {
            known.push("You approved it, but it is not in the World yet".into());
        } else if p.sovereign {
            known.push("Only you can change this".into());
        }
        let writing = self.writing(p.id);
        let all = self.snap.proposals.iter();
        match all.filter(|o| o.id != p.id && !self.writing(o.id)).count() {
            0 => {}
            1 => known.push("1 more change waits".into()),
            n => known.push(format!("{n} more changes wait")),
        }
        let choices = [(Pick::Open, "Read it"), (Pick::Talk, "Talk it over")]
            .map(|(pick, word)| (Choice::Change(p.id, pick), word.to_owned()));
        let head = self.proposal_title(p);
        let knot = if writing {
            span("◆", s.dim)
        } else {
            span("⚑", s.red)
        };
        self.card(out, knot, &head, &known, &choices, w, s);
        out.push(bare(s));
    }

    /// The card of each change that waits. Returns the rows of choices under the one selected.
    pub(super) fn proposal_cards(
        &self,
        rows: &mut Vec<Row>,
        sel: Option<DeckKey>,
        w: usize,
        s: Sty,
    ) -> usize {
        let mut below = 0;
        for p in &self.snap.proposals {
            let here = sel == Some(DeckKey::Proposal(p.id));
            let gutter = self
                .mark(Fresh::Proposal(p.id))
                .map_or_else(|| " ".to_owned(), String::from);
            let writing = self.writing(p.id);
            let whose = match p.sovereign {
                _ if writing => "Being written into the World · ",
                true => "Sovereign · ",
                false => "",
            };
            let text = format!("{whose}{}: {}", self.proposal_title(p), p.rationale);
            let mark = if writing {
                span("◆ ", s.dim)
            } else {
                span("⚑ ", s.red)
            };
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
                    vec![span(gutter.clone(), s.base), mark.clone()]
                } else {
                    vec![span("   ", s.base)]
                };
                line.push(span(text, s.base));
                rows.push((Line::from(line), here));
            }
            if here {
                let choices = self.deck_choice_rows(self.change_choices(p), w, s);
                below = choices.len();
                rows.extend(choices.into_iter().map(|line| (line, false)));
            }
        }
        below
    }

    /// The logbook tells that git's hooks wrote `p` differently.
    fn altered(&self, p: &Proposal) -> bool {
        let told =
            |e: &Entry| e.cites == [Cite::Ref(Ref::Proposal(p.id))] && e.text.contains(ALTERED);
        self.snap.log.iter().any(told)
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
                    let but = if self.altered(&p) {
                        " · not word for word: a git hook or filter changed it"
                    } else {
                        ""
                    };
                    ("✓", format!("in the World, commit {commit}{but} · {title}"))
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
        let Some(p) = open.filter(|p| narrow && self.proposals.read == Some(p.id)) else {
            return false;
        };
        if area.width < 4 || area.height < 2 {
            return false;
        }
        let choices = self.deck_choice_rows(self.change_choices(p), area.width.into(), s);
        let rows = (choices.len() as u16).min(area.height - 1);
        let page = Rect {
            x: area.x + 1,
            width: area.width - 2,
            height: area.height - rows,
            ..area
        };
        self.proposal_pane(buf, page, p.id, s);
        for (y, line) in (area.height - rows..).zip(&choices) {
            put(buf, area, y, line);
        }
        true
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
        say(&revealed(&p.rationale), s.base);
        say("", s.base);
        let role = self.snap.execs.iter().find(|e| e.id == p.execution);
        let role = role.map_or("a crew", |e| e.role.as_str());
        say(&format!("{} · proposed by {role}", p.id), s.dim);
        let task = self.snap.exec_task.get(&p.execution);
        if let Some(t) = task.and_then(|t| self.snap.task(*t)) {
            say(&format!("for {} · {}", t.title, t.id), s.dim);
        }
        if self.writing(p.id) {
            say(
                "You approved it, and it is being written into the World. The hooks of its git may take a while.",
                s.bold,
            );
        } else if let Some((Inscription::Failed(why), _)) = &p.inscription {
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
        } else if self.is_stale(p) && !self.writing(p.id) {
            say(
                "The file changed after this was proposed, so approving it will be refused. Reject it, and ask for it again.",
                s.bold,
            );
        }
        say("why · how it came to this", s.dim);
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
        // what is approved is shown whole: a character that cannot be seen is spelled
        let (base, after) = (&*revealed(base), revealed(&after));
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
        let choices = self.change_choices(p);
        let enter = match choices[self.answer.min(choices.len() - 1)].0 {
            Choice::Change(_, Pick::Open) => "read it",
            Choice::Change(_, Pick::Approve) => "approve · it is final",
            Choice::Change(_, Pick::Again) => "try again",
            Choice::Change(_, Pick::Reject) => "reject · it is final",
            Choice::Change(_, Pick::Because | Pick::Talk) => "write",
            _ => "why",
        };
        let mut out = pairs(&[("↑↓", "move"), ("←→", "choose"), ("Enter", enter)]);
        let (rows, height) = self.proposals.rows.get();
        let paged = self.proposals.page.get();
        if rows > height && (!paged || self.proposals.read == Some(id)) {
            out.extend(pairs(&[("PgUp PgDn", "read")]));
        }
        if self.proposals.page.get() && self.proposals.read == Some(id) {
            out.extend(pairs(&[("Esc", "back")]));
        }
        out
    }
}
