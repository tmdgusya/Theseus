//! A change to the World as the Deck shows it: a card among what needs you, and a pane with where
//! it came from and what it does, line by line. What comes is bright, what goes is dim: red stays
//! for what stands in the way.

use theseus_canon::{Change, ConceptId, DiffLine};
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
        let (verb, title) = match p.op() {
            "create" => ("Add", p.title()),
            "deprecate" => ("Retire", known),
            _ => ("Change", known),
        };
        format!("{verb} “{}”", title.unwrap_or(&p.target))
    }

    /// What the box calls the change it is about.
    pub(super) fn change_name(&self, id: ProposalId) -> String {
        self.proposal(id)
            .map_or_else(|| id.to_string(), |p| self.proposal_title(p))
    }

    /// The conversation's card for the changes that wait, `p` the first. It is decided where it can
    /// be read, not here.
    pub(super) fn change_card(&self, out: &mut Vec<Said>, p: &Proposal, w: usize, s: Sty) {
        let mut known = vec![md::flat(&p.rationale)];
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
                true => "Only you decide · ",
                false => "",
            };
            let text = format!(
                "{whose}{}: {}",
                self.proposal_title(p),
                md::flat(&p.rationale)
            );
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
                "" => "Reject it, without a reason? It is final.".to_owned(),
                why => format!("Reject it, because “{why}”? It is final."),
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
                Some((Inscription::Applied { .. }, _)) => {
                    let but = if self.altered(&p) {
                        " · not word for word: a git hook or filter changed it"
                    } else {
                        ""
                    };
                    ("✓", format!("in the World{but} · {title}"))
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
                "The project stands on this, and only you can change it",
                s.bold,
            );
        }
        out.push(Line::default());
        out.extend(md::lines(&revealed(&p.rationale), s.base, w, s));
        out.push(Line::default());
        let mut say = |text: &str, style: Style| {
            let lines = wrap(text, w).into_iter();
            out.extend(lines.map(|l| Line::from(span(l, style))));
        };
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
        // what people read first, then the header the machine reads; what is approved is shown
        // whole, and a character that cannot be seen is spelled
        let show = |file: &str| {
            let (said, header) = parts(file);
            (revealed(&said), revealed(&header))
        };
        let (mut was, mut now) = (show(base), show(&after));
        if was == now && base != after {
            // only in how the header is written
            let whole = |file: &str| (revealed(file), String::new());
            (was, now) = (whole(base), whole(&after));
        }
        let mut lines = theseus_canon::diff(&was.0, &now.0);
        let texts = lines.len();
        lines.extend(theseus_canon::diff(&was.1, &now.1));
        let (come, go) = theseus_canon::tally(&lines);
        let whole = if base.is_empty() {
            " · a new file"
        } else {
            ""
        };
        let mut out = vec![Line::from(vec![
            span("What changes ", s.bold),
            span(format!("+{come} -{go}{whole}"), s.dim),
        ])];
        for (n, line) in lines.into_iter().enumerate() {
            if n == texts {
                out.push(Line::default());
                out.push(Line::from(span("Its header", s.bold)));
                if base.is_empty() {
                    // all of it is new: on as few rows as it takes
                    let mut all = String::new();
                    for line in now.1.lines().map(str::trim) {
                        // what stands under a name goes on right behind it
                        if !all.is_empty() {
                            all.push_str(if all.ends_with(':') { " " } else { " · " });
                        }
                        all.push_str(line);
                    }
                    let rows = wrap(&all, w).into_iter();
                    out.extend(rows.map(|l| Line::from(span(l, s.dim))));
                    break;
                }
            }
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
        let picked = match self.answer {
            Some(Choice::Change(of, pick)) if of == p.id => Some(pick),
            _ => None,
        };
        let read = self.proposals.read == Some(id);
        let rejecting = self.rejecting(id).is_some();
        let enter = picked.map(|pick| match pick {
            Pick::Open => "read it",
            Pick::Approve => "approve · it is final",
            Pick::Again => "try again",
            Pick::Reject => "read it once more, then reject",
            Pick::Final => "reject · it is final",
            Pick::Because | Pick::Talk => "write",
            Pick::Keep => "leave it",
            Pick::Why => "why",
        });
        let choose = ("←→", "choose");
        let mut out = match enter {
            Some(enter) => pairs(&[("Enter", enter), choose]),
            None if rejecting => pairs(&[choose]),
            None => pairs(&[choose, ("Enter", if read { "why" } else { "read it" })]),
        };
        let (rows, height) = self.proposals.rows.get();
        if read && rows > height {
            out.extend(pairs(&[("↑↓", "read")]));
        }
        if !read && picked.is_none() {
            out.extend(pairs(&[("↑↓", "move")]));
            if rows > height && !self.proposals.page.get() {
                out.extend(pairs(&[("PgUp PgDn", "read")]));
            }
        }
        if rejecting || picked.is_some() {
            out.extend(pairs(&[("Esc", "leave it")]));
        } else if read {
            out.extend(pairs(&[("Esc", "back")]));
        }
        out
    }
}

/// A file as people read it, and its header: its title, its description and the text, then the
/// other lines of the frontmatter.
fn parts(file: &str) -> (String, String) {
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

#[cfg(test)]
mod tests {
    use super::parts;

    #[test]
    fn a_file_reads_as_its_title_and_text_and_no_line_of_its_header_is_lost() {
        let file = "---\ntype: Goal\ntitle: \"Tidy links\"\ndescription: >-\n  Every link\n  leads somewhere.\ntheseus:\n  horizon: epoch\n---\nWhy.\n";
        let (said, header) = parts(file);
        assert_eq!(said, "Tidy links\nEvery link\nleads somewhere.\n\nWhy.\n");
        assert_eq!(header, "type: Goal\ntheseus:\n  horizon: epoch\n");
        assert_eq!(parts("Just text\n"), ("Just text\n".into(), String::new()));
    }
}
