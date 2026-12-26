//! A change to the World as the Deck shows it: a card among what needs you, and a pane with where
//! it came from and what it does, line by line. What comes is bright, what goes is dim: red stays
//! for what stands in the way.

use theseus_canon::{Change, ConceptId, DiffLine};

use theseus_ledger::{
    ALTERED, Base, Inscription, Origin, Proposal, ProposalAuthor, ProposalId, Ref, Verdict,
    revealed,
};

use super::chat::{Said, bare};
use super::*;
use crate::app::Choice;
use crate::header::{Fact, facts, parts};
use crate::proposals::{Pick, change, pick_word};
use crate::reader::Entry;
use crate::record;

/// Most rows a card takes: the pane has the whole of it.
const CARD: usize = 3;

impl Tui {
    /// `Add “Pears”`, `Change “Be tidy”`, `Retire “Old rule”`.
    fn proposal_title(&self, p: &Proposal) -> String {
        // a change that is over is named by the page it was made to
        let was = match &p.base {
            Base::Text(text) => ConceptId::new(&p.target)
                .ok()
                .and_then(|id| Concept::parse(&id, text)?.title),
            Base::Absent | Base::Unknown => None,
        };
        let now = || {
            self.bundle
                .read(&p.target)
                .map(|c| why::title(c).to_owned())
        };
        let known = was.or_else(now);
        let known = known.as_deref();
        let t = &self.lang.change;
        let named = |title: Option<&str>| match title {
            Some(title) => theseus_lang::seen(title, self.lang).into_owned(),
            None => p.target.clone(),
        };
        match p.op() {
            "create" => t.add(&named(p.title())),
            "deprecate" => t.retire(&named(known)),
            _ => t.change(&named(known)),
        }
    }

    /// What the box calls the change it is about.
    pub(super) fn change_name(&self, id: ProposalId) -> String {
        self.proposal(id)
            .map_or_else(|| id.to_string(), |p| self.proposal_title(p))
    }

    /// The conversation's card for the changes that wait, `p` the first. It is decided where it can
    /// be read, not here.
    pub(super) fn change_card(&self, out: &mut Vec<Said>, p: &Proposal, w: usize, s: Sty) {
        let mut known = vec![md::flat(&record::reason(&p.rationale, self.lang))];
        if self.writing(p.id) {
            known.push(self.lang.change.being_written.into());
        } else if p.decision.is_some() {
            known.push(self.lang.change.not_in_yet.into());
        } else if p.sovereign {
            known.push(self.lang.change.only_you.into());
        }
        let writing = self.writing(p.id);
        let all = self.snap.proposals.iter();
        match all.filter(|o| o.id != p.id && !self.writing(o.id)).count() {
            0 => {}
            n => known.push(self.lang.change.more_wait(n)),
        }
        let choices = [Pick::Open, Pick::Talk];
        let word = |pick| pick_word(pick, self.lang).to_owned();
        let choices = choices.map(|pick| (Choice::Change(p.id, pick), word(pick)));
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
                _ if writing => self.lang.change.tag_written,
                true => self.lang.change.tag_only_you,
                false => "",
            };
            let text = format!(
                "{whose}{}: {}",
                self.proposal_title(p),
                md::flat(&record::reason(&p.rationale, self.lang))
            );
            let mark = if writing {
                span("◆ ", s.dim)
            } else {
                span("⚑ ", s.red)
            };
            let mut lines = wrap(&text, w.saturating_sub(3));
            if lines.len() > CARD {
                lines.truncate(CARD);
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
                let choices = self.change_rows(p, w, s);
                below = choices.len();
                rows.extend(choices.into_iter().map(|line| (line, false)));
            }
        }
        below
    }

    /// What stands under a change's card: a rejection to be read once more, then the choices.
    fn change_rows(&self, p: &Proposal, w: usize, s: Sty) -> Vec<Line<'static>> {
        let mut out = Vec::new();
        if let Some(why) = self.rejecting(p.id) {
            let ask = match why {
                "" => self.lang.change.reject_bare.to_owned(),
                why => self.lang.change.reject_because(&why),
            };
            let mut rows = wrap(&ask, w.saturating_sub(3));
            if rows.len() > CARD {
                rows.truncate(CARD);
                rows[CARD - 1] = fit(&format!("{} …", rows[CARD - 1]), w.saturating_sub(3));
            }
            out.extend(
                rows.into_iter()
                    .map(|r| Line::from(vec![span("   ", s.base), span(r, s.bold)])),
            );
        }
        out.extend(self.deck_choice_rows(self.change_choices(p), w, s));
        out
    }

    /// The logbook tells that git's hooks wrote `p` differently.
    fn altered(&self, p: &Proposal) -> bool {
        let told = |e: &Entry| {
            e.cites == [Cite::Ref(Ref::Proposal(p.id))] && e.text.en().contains(ALTERED)
        };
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
                _ if rejected => ("✓", self.lang.change.was_rejected(&title)),
                Some((Inscription::Applied { .. }, _)) => {
                    let but = if self.altered(&p) {
                        self.lang.change.altered
                    } else {
                        ""
                    };
                    ("✓", self.lang.change.is_in(&but, &title))
                }
                Some((Inscription::Refused(why), _)) => (
                    "✗",
                    self.lang.change.not_applied(&why.is(self.lang), &title),
                ),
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

    /// An opened proposal takes the whole view, its choices on the last row.
    /// Whether this one did.
    pub(super) fn proposal_page(
        &self,
        buf: &mut Buffer,
        area: Rect,
        sel: Option<DeckKey>,
        s: Sty,
    ) -> bool {
        let open = match sel {
            Some(DeckKey::Proposal(id)) => self.proposal(id),
            _ => None,
        };
        let Some(p) = open.filter(|p| self.proposals.read == Some(p.id)) else {
            return false;
        };
        if area.width < 4 || area.height < 2 {
            return false;
        }
        let choices = self.change_rows(p, area.width.into(), s);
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
                0 => (self.lang.change.all_read.to_owned(), "PgUp "),
                n => (self.lang.change.more_below(n), "PgDn "),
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
            say(&self.lang.change.replaced_by(&superseded_by), s.dim);
        }
        if p.sovereign {
            say(self.lang.change.stands_on_it, s.bold);
        }
        out.push(Line::default());
        out.extend(md::lines(
            &revealed(&record::reason(&p.rationale, self.lang)),
            s.base,
            w,
            s,
        ));
        out.push(Line::default());
        let mut say = |text: &str, style: Style| {
            let lines = wrap(text, w).into_iter();
            out.extend(lines.map(|l| Line::from(span(l, style))));
        };
        say(&self.proposer(p), s.dim);
        if self.writing(p.id) {
            say(self.lang.change.writing, s.bold);
        } else if let Some((Inscription::Failed(why), _)) = &p.inscription {
            say(&self.lang.change.failed(&why.is(self.lang)), s.red);
        }
        if p.baseless() {
            say(self.lang.change.baseless, s.bold);
        } else if self.is_stale(p) && !self.writing(p.id) {
            say(self.lang.change.stale, s.bold);
        }
        out
    }

    /// Who wants the change, and at which work it came up.
    fn proposer(&self, p: &Proposal) -> String {
        let exec = self.snap.execs.iter().find(|e| e.id == p.execution);
        let task = self.snap.exec_task.get(&p.execution);
        let task = task.and_then(|t| self.snap.task(*t));
        match p.author {
            ProposalAuthor::Human => self.lang.change.by_you.into(),
            ProposalAuthor::Captain => self.lang.change.by_theseus.into(),
            ProposalAuthor::Crew if exec.is_some_and(|e| e.origin == Origin::Dream) => {
                self.lang.change.by_dream.into()
            }
            ProposalAuthor::Crew => match task {
                Some(t) => self.lang.change.by_crew_at(&t.title),
                None => self.lang.change.by_crew.into(),
            },
        }
    }

    /// What `header` of the page a change is about says, on one line for each thing; `None`: it
    /// cannot be told in words.
    fn header_facts(&self, p: &Proposal, header: &str) -> Option<Vec<Fact>> {
        facts(&self.bundle, &p.target, header, self.lang)
    }

    fn proposal_diff(&self, p: &Proposal, w: usize, s: Sty) -> Vec<Line<'static>> {
        let Some(change) = change(p) else {
            return vec![Line::from(span(self.lang.change.unreadable, s.red))];
        };
        // without a base, the file as it is now is the nearest thing to compare with
        let base = match &p.base {
            Base::Text(text) => text.as_str(),
            Base::Absent => "",
            Base::Unknown => self.bundle.markdown(&p.target).unwrap_or(""),
        };
        let after = change.after(base);
        // what people read first, then what the header says; what is approved is told whole, and a
        // character that cannot be seen is spelled
        let ((said_was, head_was), (said_now, head_now)) = (parts(base), parts(&after));
        let (mut was, mut now) = (revealed(&said_was), revealed(&said_now));
        if was == now && head_was == head_now && base != after {
            // only in how the header is written
            (was, now) = (revealed(base), revealed(&after));
        }
        let texts = theseus_canon::diff(&was, &now);
        let whole = if base.is_empty() {
            self.lang.change.new_file
        } else {
            ""
        };
        let told = self
            .header_facts(p, &head_was)
            .zip(self.header_facts(p, &head_now));
        let mut usual = String::new();
        let (raw_was, raw_now) = (revealed(&head_was), revealed(&head_now));
        let (facts_was, facts_now);
        let (title, about) = match told {
            Some((was, mut now)) => {
                if base.is_empty() {
                    // as good as every page says it: on as few rows as it takes
                    for f in now.iter().filter(|f| f.usual) {
                        usual.push_str(&format!("{}. ", f.text));
                    }
                    now.retain(|f| !f.usual);
                }
                let lines = |facts: Vec<Fact>| -> String {
                    let lines = facts.into_iter().map(|f| f.text + "\n");
                    lines.collect()
                };
                (facts_was, facts_now) = (lines(was), lines(now));
                if !base.is_empty() && facts_was == facts_now && head_was != head_now {
                    usual = self.lang.change.same_said.into();
                }
                let mut differs = theseus_canon::diff(&facts_was, &facts_now);
                differs.retain(|l| matches!(l, DiffLine::New(_) | DiffLine::Gone(_)));
                (self.lang.change.about_page, differs)
            }
            None => (
                self.lang.change.its_header,
                theseus_canon::diff(&raw_was, &raw_now),
            ),
        };
        let (come, go) = theseus_canon::tally(&texts);
        let (more, less) = theseus_canon::tally(&about);
        let (come, go) = (come + more, go + less);
        let mut out = vec![Line::from(vec![
            span(self.lang.change.what_changes, s.bold),
            span(format!("+{come} -{go}{whole}"), s.dim),
        ])];
        out.extend(diff_rows(&texts, w, s));
        if !(usual.is_empty() && about.is_empty()) {
            out.push(Line::default());
            out.push(Line::from(span(title, s.bold)));
            let rows = wrap(usual.trim_end(), w).into_iter();
            let rows = rows.filter(|r| !r.is_empty());
            out.extend(rows.map(|l| Line::from(span(l, s.dim))));
            out.extend(diff_rows(&about, w, s));
        }
        out
    }

    pub(super) fn proposal_keys(&self, id: ProposalId) -> Vec<(String, String)> {
        let Some(p) = self.proposal(id) else {
            return Vec::new();
        };
        let picked = match self.answer {
            Some(Choice::Change(of, pick)) if of == p.id => Some(pick),
            _ => None,
        };
        let read = self.proposals.read == Some(id);
        let rejecting = self.rejecting(id).is_some();
        let enter = picked.map(|pick| match pick {
            Pick::Open => self.lang.keys.read_it,
            Pick::Approve => self.lang.keys.approve,
            Pick::Again => self.lang.keys.try_again,
            Pick::Reject => self.lang.keys.reject_read,
            Pick::Final => self.lang.keys.reject,
            Pick::Because | Pick::Talk => self.lang.keys.write,
            Pick::Keep => self.lang.keys.leave_it,
            Pick::Why => self.lang.keys.why,
        });
        let choose = ("←→", self.lang.keys.choose);
        let mut out = match enter {
            Some(enter) => pairs(&[("Enter", enter), choose]),
            None if rejecting => pairs(&[choose]),
            None => pairs(&[
                choose,
                (
                    "Enter",
                    if read {
                        self.lang.keys.why
                    } else {
                        self.lang.keys.read_it
                    },
                ),
            ]),
        };
        let (rows, height) = self.proposals.rows.get();
        if read && rows > height {
            out.extend(pairs(&[("↑↓", self.lang.keys.read)]));
        }
        if !read && picked.is_none() {
            out.extend(pairs(&[("↑↓", self.lang.keys.go)]));
        }
        if rejecting || picked.is_some() {
            out.extend(pairs(&[("Esc", self.lang.keys.leave_it)]));
        } else if read {
            out.extend(pairs(&[("Esc", self.lang.keys.back)]));
        }
        out
    }
}

/// Lines of a change with their marks: what comes is bright, what goes is struck out.
fn diff_rows(lines: &[DiffLine], w: usize, s: Sty) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for line in lines {
        let (mark, text, style) = match line {
            DiffLine::Same(l) => ("  ", (*l).to_owned(), s.dim),
            DiffLine::New(l) => ("+ ", (*l).to_owned(), s.base),
            DiffLine::Gone(l) => (
                "- ",
                (*l).to_owned(),
                s.dim.add_modifier(Modifier::CROSSED_OUT),
            ),
            DiffLine::Skip(n) => ("  ", s.lang.change.as_they_were(*n), s.dim),
        };
        for (k, part) in wrap(&text, w.saturating_sub(2)).into_iter().enumerate() {
            let lead = if k == 0 { mark } else { "  " };
            let lead_style = if mark == "+ " { s.bold } else { s.dim };
            out.push(Line::from(vec![span(lead, lead_style), span(part, style)]));
        }
    }
    out
}
