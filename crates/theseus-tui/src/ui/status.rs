//! What is under way, told beside the talk: in the margin right of it where the window is wide
//! enough, else in one line between the talk and the box. The talk keeps its column whatever stands
//! there, and nothing here takes a key: it is read only, and what can be done about it is done in
//! the talk or on Work.

use theseus_lang::Lang;
use theseus_ledger::{TaskId, TaskStatus};

use super::chat::Said;
use super::*;
use crate::light;
use crate::sea::Standing;
use crate::started::typed_of;
use crate::talk::Offer;
use crate::underway::{Ask, Group, How, Over, Work};

/// The room between the talk and the panel, the panel, and what is left free at the edge.
const GAP: u16 = 3;
const PANEL: u16 = 30;
const SPARE: u16 = 1;
/// From this width on the panel has room. The talk stands in the middle, so the left is as wide.
const WIDE: u16 = chat::COLUMN + 2 * (GAP + PANEL + SPARE);
/// Fewer rows than this between the header and the box, and the line leaves them to the talk.
const ROWS: u16 = 6;
/// The room between the parts of the line, and the least that is worth to say of a title there.
const APART: usize = 3;
const SOME: usize = 14;
/// So many rows of the words that work came from stand in the panel.
const QUOTE: usize = 4;
/// Where what is under way is told: in one place on every screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Place {
    /// Right of the talk.
    Panel,
    /// In a line above the box, which has a row of its own.
    Line,
    /// In the header: how many work and how many wait.
    #[default]
    Header,
}

/// What the line tells of first: a sign, what it is, more about it, and what is said of it to the
/// last.
struct Lead {
    kind: Kind,
    sign: &'static str,
    what: String,
    about: String,
    last: String,
}

/// What the line counts.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Asks,
    Failed,
    Works,
    Waits,
    /// It ended otherwise, and is not counted.
    Over,
}

/// Rows of the panel that stand or fall together.
struct Block {
    rows: Vec<Line<'static>>,
    /// How many pieces of work, questions and changes they tell of.
    tells: usize,
}

impl Block {
    fn of(rows: Vec<Line<'static>>) -> Block {
        Block { rows, tells: 1 }
    }

    fn bare() -> Block {
        Block {
            rows: vec![Line::default()],
            tells: 0,
        }
    }
}

fn height(blocks: &[Block]) -> usize {
    blocks.iter().map(|b| b.rows.len()).sum()
}

/// `left` and, at the end of `w` columns, `right`: `left` is cut where it has no room.
fn ends(left: Vec<Span<'static>>, right: Vec<Span<'static>>, w: usize) -> Line<'static> {
    let end: usize = right.iter().map(|sp| width(&sp.content)).sum();
    let mut line = match end {
        0 => clip(left, w),
        _ => clip(left, w.saturating_sub(end + 1)),
    };
    let gap = w.saturating_sub(line.width() + end);
    line.spans.push(span(" ".repeat(gap), Style::new()));
    line.spans.extend(right);
    line
}

/// A sign and a title, and at the end of the row when or for how long.
fn titled(sign: &str, title: &str, end: String, st: Style, w: usize, s: Sty) -> Line<'static> {
    let gap = usize::from(!end.is_empty());
    let room = w.saturating_sub(width(sign) + 1 + gap + width(&end));
    let left = vec![span(format!("{sign} {}", fit_title(title, room)), st)];
    ends(left, vec![span(end, s.dim)], w)
}

fn under(text: &str, w: usize, s: Sty) -> Line<'static> {
    Line::from(span(format!("  {}", fit(text, w.saturating_sub(2))), s.dim))
}

impl Work {
    fn sign(&self) -> &'static str {
        if self.goes() { "█" } else { "▒" }
    }

    /// For how long somebody has been on it, in whole minutes, or for how long it has been quiet.
    fn time(&self, lang: Lang) -> String {
        if let Some(q) = self.quiet() {
            return lang.panel.quiet(&session::lasted(q, lang));
        }
        let since = self.since.filter(|_| self.goes());
        since.map_or_else(String::new, |since| match app::now() - since {
            secs if secs < 60 => lang.panel.moment.into(),
            secs => lang.panel.lasts(&session::lasted(secs, lang)),
        })
    }

    /// What it is at, or what it waits for.
    fn at(&self, lang: Lang) -> &str {
        match (self.stands, &self.doing) {
            (_, Some(doing)) => doing,
            (Standing::Works, _) => lang.panel.thinking,
            (Standing::Stopping, _) => lang.work.stops,
            _ if self.queued => lang.panel.its_turn,
            (Standing::Left, _) => lang.work.cut_off,
            _ => lang.stand.setting_out,
        }
    }

    /// Somebody is on it, and it was heard of not long ago. A script and a dream have no row for
    /// oars.
    fn rows_on(&self) -> bool {
        self.task.is_some() && self.goes() && self.quiet().is_none()
    }

    /// Under the title of its goal, if it has one. `oars`: how they stand in this frame, for work
    /// that somebody is on.
    fn rows(
        &self,
        goal: Option<&str>,
        oars: Option<&'static str>,
        fully: bool,
        w: usize,
        (lang, s): (Lang, Sty),
    ) -> Block {
        let title = match goal == Some(&*self.title) {
            true => lang.work.work_on_it,
            false => &self.title,
        };
        let mut rows = vec![titled(self.sign(), title, self.time(lang), s.base, w, s)];
        // a script and a dream say what they are by their name
        if fully && self.task.is_some() {
            rows.push(match oars {
                Some(oars) => {
                    let at = fit(self.at(lang), w.saturating_sub(3 + width(oars)));
                    let oars = span(format!("  {oars} "), s.bold);
                    Line::from(vec![oars, span(at, s.dim)])
                }
                None => under(self.at(lang), w, s),
            });
        }
        Block::of(rows)
    }
}

impl Over {
    /// The sign Work has for it, and how it ended where that is not plain from it.
    fn shown(&self, lang: Lang) -> (&'static str, &'static str) {
        let t = &lang.stand;
        match self.how {
            How::Done => ("░", ""),
            How::Partial => ("▒", t.in_part),
            How::Blocked => ("▒", t.blocked),
            How::Stopped => ("░", t.stopped),
            How::Failed => ("✗", t.failed),
        }
    }

    fn row(&self, w: usize, (lang, s): (Lang, Sty)) -> Block {
        let (sign, how) = self.shown(lang);
        let at = work::stamp(&self.at, lang);
        let end = if how.is_empty() {
            at
        } else {
            format!("{how} {at}")
        };
        let st = match self.news {
            true if self.how == How::Failed => s.red,
            true => s.base,
            false => s.dim,
        };
        Block::of(vec![titled(sign, &self.title, end, st, w, s)])
    }
}

impl Ask {
    /// The question and under it who asks, with the key that leads to it if this is the first.
    fn rows(&self, key: Option<&str>, w: usize, (lang, s): (Lang, Sty)) -> Block {
        let t = &lang.panel;
        let what = format!("⚑ {}", fit(&self.what, w.saturating_sub(2)));
        let (about, does) = match (&self.title, self.change) {
            (_, true) => (t.change, t.read),
            (Some(title), _) => (title.as_str(), t.answer),
            (None, _) => ("", t.answer),
        };
        let mut right = Vec::new();
        if let Some(key) = key {
            let does = format!(" {does}");
            right.push(span(key.to_owned(), s.bold));
            if 3 + width(about) + width(key) + width(&does) <= w {
                right.push(span(does, s.dim));
            }
        }
        let about = vec![span(format!("  {about}"), s.dim)];
        Block::of(vec![span(what, s.red).into(), ends(about, right, w)])
    }
}

impl Tui {
    /// Where what is under way is told on a screen like `area`. Nothing else decides it. The line
    /// is there while work is open, or its end was not seen; not on Work, which tells it all.
    pub(super) fn tells(&self, area: Rect) -> Place {
        // the ship sails off over the whole width, and the globe draws its streams from there
        let sails = self.cast_off.is_some_and(|at| at.elapsed() < app::CAST_OFF);
        let globe = self.first_goal.as_ref().is_some_and(|f| f.globe.is_some());
        if self.connect.is_open() || self.at_home() || sails || globe {
            return Place::Header;
        }
        if self.bridge.panel() && area.width >= WIDE {
            return Place::Panel;
        }
        // the header, its rule and the footer, and the box with the question before yolo on it
        let rest = 2 + u16::from(!self.is_short(area)) + 1 + 1;
        let boxed = self.box_height(area);
        let boxed = boxed + self.before_yolo_height(area, boxed);
        let free = area.height.saturating_sub(rest + boxed);
        match self.view != View::Deck && free >= ROWS && self.underway.is_open() {
            true => Place::Line,
            false => Place::Header,
        }
    }

    /// Something that waits for the sovereign has just come.
    pub(super) fn asks_anew(&self) -> bool {
        let asked = self.snap.open_petitions().map(|p| Fresh::Petition(p.id));
        let proposed = self.snap.proposals.iter().map(|p| Fresh::Proposal(p.id));
        // every one of them is shown, and none is new after that
        asked
            .chain(proposed)
            .filter(|f| self.mark(*f).is_some())
            .count()
            > 0
    }

    /// Over what is said about work that was started: its name, and how it stands.
    pub(super) fn started(&self, o: &Offer, w: usize, s: Sty) -> Said {
        // where it ended says the same, and is what can be picked then
        let picked = o.status == TaskStatus::Active && self.picks_work(o.task);
        let how = self.how_it_stands(o.task, o.status);
        let failed = o.status == TaskStatus::Failed && !self.snap.stopped(o.task);
        let mut row = self.tag(&o.title, &how, (failed, picked), w, s);
        // the cursor is not painted over
        row.glints = self.glints(o.task).filter(|_| !picked && !failed);
        row
    }

    /// How wide the name of `task` is, if light goes over it: somebody is on it, and it was heard
    /// of not long ago. The panel and the talk both ask here, so the two are lit alike.
    fn glints(&self, task: TaskId) -> Option<usize> {
        let mut works = self.underway.works();
        let work = works.find(|w| w.task == Some(task))?;
        (work.rows_on() && work.stands == Standing::Works).then(|| width(&work.title))
    }

    /// `name`, for the light to go over. It begins `from` columns into a name that is `whole`
    /// columns wide. How long the light takes follows from the whole name, however much of it is
    /// shown: the same work moves alike wherever it stands, and other work does not.
    pub(super) fn glint(&self, name: &Span, from: usize, whole: usize) -> Vec<Span<'static>> {
        if !self.motion {
            return vec![span(name.content.to_string(), name.style)];
        }
        let mut x = from;
        let letters = name.content.graphemes(true).map(|g| {
            let style = light::marked(name.style, x, whole);
            x += width(g);
            span(g.to_owned(), style)
        });
        letters.collect()
    }

    /// The name of work in one row, above whatever is about it. The same name stands wherever
    /// something is, so that what is far apart is found together.
    pub(super) fn tag(
        &self,
        title: &str,
        how: &str,
        (failed, picked): (bool, bool),
        w: usize,
        s: Sty,
    ) -> Said {
        let how = format!(" · {}", fit(how, w / 2));
        let title = fit_title(&md::flat(title), w.saturating_sub(2 + width(&how)));
        let (name, rest) = match (picked, failed) {
            (true, _) => (self.cursor(s), self.cursor(s)),
            (_, true) => (s.red, s.red),
            _ => (s.base, s.dim),
        };
        let knot = match failed {
            true => span("✗", s.red),
            false => span("│", s.dim),
        };
        let row = vec![span("↳ ", rest), span(title, name), span(how, rest)];
        let mut row = Said::new(knot, row);
        row.picked = picked;
        row
    }

    pub(super) fn picks_work(&self, task: TaskId) -> bool {
        self.chat.pick == Some(Choice::Open(task))
    }

    /// How work that was started stands: for how long somebody is on it, what it waits for, or how
    /// it ended.
    fn how_it_stands(&self, task: TaskId, status: TaskStatus) -> String {
        let (t, stand) = (&self.lang.panel, &self.lang.stand);
        match status {
            TaskStatus::Active => match self.stands(task) {
                Standing::Asks => t.asks.to_owned(),
                Standing::Works => {
                    let mut works = self.underway.works();
                    let time = works.find(|w| w.task == Some(task));
                    let time = time.map(|w| w.time(self.lang)).filter(|t| !t.is_empty());
                    time.unwrap_or_else(|| stand.working.into())
                }
                Standing::Stopping => self.lang.work.stops.into(),
                _ if self.queued(task) => t.its_turn.into(),
                Standing::Left => self.lang.work.cut_off.into(),
                _ => stand.setting_out.into(),
            },
            TaskStatus::Failed | TaskStatus::Blocked if self.snap.stopped(task) => {
                stand.stopped.into()
            }
            _ => status.said(self.lang).into(),
        }
    }

    /// The work that was picked in the talk, in place of the list: its name, how it stands and
    /// what it is at, the words it came from and what ran for it. `None`: the list is there.
    fn picked_work(&self, w: usize, h: usize, s: Sty) -> Option<Vec<Line<'static>>> {
        let id = self.chat.shows.filter(|_| self.view == View::Chat)?;
        let task = self.snap.task(id)?;
        let mut rows = Vec::new();
        let asks = self.underway.asks.len();
        if asks > 0 {
            let heading = span(self.lang.panel.heading(&asks), s.red);
            rows.extend([heading.into(), Line::default()]);
        }
        let name = wrap(&md::flat(task.called(self.lang)), w.saturating_sub(2));
        let (glints, mut from) = (self.glints(id), 0);
        for (i, part) in name.into_iter().enumerate() {
            let lead = if i == 0 { "↳ " } else { "  " };
            let (wide, part) = (width(&part), span(part, s.bold));
            let mut row = vec![span(lead, s.dim)];
            match glints {
                Some(whole) => row.extend(self.glint(&part, from, whole)),
                None => row.push(part),
            }
            from += wide + 1;
            rows.push(row.into());
        }
        rows.push(under(&self.how_it_stands(id, task.status), w, s));
        let mut works = self.underway.works();
        if let Some(work) = works.find(|w| w.task == Some(id) && w.goes()) {
            rows.push(under(work.at(self.lang), w, s));
        }
        let offer = self.snap.talk.offers().find(|o| o.task == id);
        let words = offer.and_then(|o| o.brief.said.last());
        if let Some(words) = words.and_then(|q| typed_of(&q.words)) {
            rows.extend([Line::default(), span(self.lang.card.said, s.dim).into()]);
            let mut words = wrap(&format!("“{words}”"), w);
            if words.len() > QUOTE {
                words.truncate(QUOTE);
                if let Some(last) = words.last_mut() {
                    *last = fit(&format!("{last} …"), w);
                }
            }
            rows.extend(words.into_iter().map(|row| Line::from(span(row, s.base))));
        }
        rows.push(Line::default());
        rows.extend(self.ran_for(id, w, s));
        if rows.len() > h {
            rows.truncate(h.saturating_sub(1));
            rows.push(span("…", s.dim).into());
        }
        Some(rows)
    }

    /// What presses most: the oldest question, else the newest failure and then the newest end
    /// that were not seen, else the work begun last.
    fn lead(&self) -> Option<Lead> {
        let (now, lang) = (&self.underway, self.lang);
        if let Some(ask) = now.asks.first() {
            let about = if ask.change {
                Some(lang.panel.change)
            } else {
                ask.title.as_deref()
            };
            return Some(Lead {
                kind: Kind::Asks,
                sign: "⚑",
                what: ask.what.clone(),
                about: about.map_or_else(String::new, |a| format!(" · {a}")),
                last: String::new(),
            });
        }
        let news = now.ended.iter().find(|o| o.news);
        if let Some(over) = now.failures().next().or(news) {
            let (sign, how) = over.shown(lang);
            let last = match over.how {
                How::Done => lang.stand.done.to_owned(),
                _ => format!("{how} {}", work::stamp(&over.at, lang)),
            };
            return Some(Lead {
                kind: match over.how {
                    How::Failed => Kind::Failed,
                    _ => Kind::Over,
                },
                sign,
                what: over.title.clone(),
                about: String::new(),
                last: format!(" · {last}"),
            });
        }
        let work = now.newest()?;
        let time = Some(work.time(lang)).filter(|t| !t.is_empty());
        Some(Lead {
            kind: if work.goes() {
                Kind::Works
            } else {
                Kind::Waits
            },
            sign: work.sign(),
            what: work.title.clone(),
            about: format!(" · {}", work.at(lang)),
            last: time.map_or_else(String::new, |t| format!(" · {t}")),
        })
    }

    /// The line, `w` columns wide: what presses most, how many there are of each kind where that
    /// is more than it says itself, and the key where something waits. In a narrow window what
    /// waits its turn is left out first, then who works, then what else is said of the first is cut
    /// and left out; that itself is cut last, and what failed and the key stay. `keyed`: with the
    /// key.
    pub(super) fn told_in_short(&self, w: usize, keyed: bool, s: Sty) -> Option<Line<'static>> {
        let (now, t) = (&self.underway, &self.lang.panel);
        let lead = self.lead()?;
        let working = now.works().filter(|w| w.goes()).count();
        // one that is told of already is not counted as well
        let counts = [
            (Kind::Asks, now.asks.len()),
            (Kind::Failed, now.failures().count()),
            (Kind::Works, working),
            (Kind::Waits, now.works().count() - working),
        ];
        let counts = counts.into_iter();
        let counts = counts.filter(|(kind, n)| *n > usize::from(*kind == lead.kind));
        let counts: Vec<(Kind, Span)> = counts
            .map(|(kind, n)| match kind {
                Kind::Asks => (kind, span(self.lang.view.wants_you(n), s.red)),
                Kind::Failed => (kind, span(self.lang.panel.failed(&n), s.red)),
                Kind::Works => (kind, span(self.lang.view.working(&n), s.dim)),
                Kind::Waits | Kind::Over => (kind, span(self.lang.panel.waits(&n), s.dim)),
            })
            .collect();
        let right = |without: &[Kind]| {
            let all = counts.iter().filter(|(kind, _)| !without.contains(kind));
            let mut out: Vec<Span> = Vec::new();
            for (_, count) in all {
                if !out.is_empty() {
                    out.push(span(" · ", s.dim));
                }
                out.push(count.clone());
            }
            if let Some(ask) = now.asks.first().filter(|_| keyed) {
                if !out.is_empty() {
                    out.push(span(" ".repeat(APART), s.base));
                }
                let does = if ask.change { t.read } else { t.answer };
                out.push(span(View::Deck.key(), s.bold));
                out.push(span(format!(" {does}"), s.dim));
            }
            out
        };
        let st = match lead.kind {
            Kind::Asks | Kind::Failed => s.red,
            _ => s.base,
        };
        // the text stands under that of the talk
        let left = |what: String, about: &str| {
            vec![
                span(cell(lead.sign, 3), st),
                span(what, st),
                span(about.to_owned(), s.dim),
                span(lead.last.clone(), s.dim),
            ]
        };
        let wide = |spans: &[Span]| -> usize { spans.iter().map(|sp| width(&sp.content)).sum() };
        let gap = |right: &[Span]| if right.is_empty() { 0 } else { APART };
        let calm = [Kind::Waits, Kind::Works];
        let rights = (0..=calm.len()).map(|n| right(&calm[..n]));
        let room = |right: &[Span]| w.saturating_sub(gap(right) + wide(right));
        let whole = wide(&left(lead.what.clone(), &lead.about));
        let mut rights = rights.skip_while(|right| whole > room(right));
        if let Some(right) = rights.next() {
            return Some(ends(left(lead.what.clone(), &lead.about), right, w));
        }
        let right = right(&calm);
        // of what is said of the first some words, or nothing
        let bare = wide(&left(lead.what.clone(), ""));
        let about = room(&right).saturating_sub(bare);
        let about = if about < SOME {
            String::new()
        } else {
            fit(&lead.about, about)
        };
        let what = fit(
            &lead.what,
            room(&right).saturating_sub(bare - width(&lead.what)),
        );
        Some(ends(left(what, &about), right, w))
    }

    /// The panel, in the margin of `area` from the row `top` on. It is drawn over whatever else has
    /// the whole width.
    pub(super) fn panel(&self, buf: &mut Buffer, area: Rect, top: u16, s: Sty) {
        let col = chat::column(area);
        let place = Rect {
            x: col.x + col.width + GAP,
            y: top,
            width: PANEL,
            height: (area.y + area.height - 1).saturating_sub(top),
        };
        let (w, h) = (usize::from(place.width), usize::from(place.height));
        let rows = self.picked_work(w, h, s);
        let rows = rows.unwrap_or_else(|| self.panel_rows(w, h, s));
        for (dy, row) in (0..).zip(&rows) {
            put(buf, place, dy, row);
        }
    }

    /// At most `h` rows of what is under way. What ended gives way first, then what work is at,
    /// then the work that comes last; what waits for the sovereign and what failed stand on top.
    fn panel_rows(&self, w: usize, h: usize, s: Sty) -> Vec<Line<'static>> {
        let mut told = self.open_blocks(true, w, s);
        if height(&told) > h {
            told = self.open_blocks(false, w, s);
        }
        let failed = |o: &&Over| o.news && o.how == How::Failed;
        let ended = self.underway.ended.iter().filter(|o| !failed(o));
        // an empty row and the heading go before them
        let room = h.saturating_sub(height(&told) + 2);
        let mut ended: Vec<Block> = ended.take(room).map(|o| o.row(w, (self.lang, s))).collect();
        if let Some(first) = ended.first_mut() {
            let heading = span(self.lang.panel.ended, s.dim);
            first.rows.insert(0, heading.into());
        }
        if !told.is_empty() && !ended.is_empty() {
            told.push(Block::bare());
        }
        told.extend(ended);
        let mut left = 0;
        while height(&told) > h.saturating_sub(usize::from(left > 0)) {
            left += told.pop().map_or(0, |b| b.tells);
        }
        let mut rows: Vec<Line> = told.into_iter().flat_map(|b| b.rows).collect();
        if left > 0 {
            let mut more = vec![span(self.lang.panel.more(&left), s.dim)];
            if self.view != View::Deck {
                // Tab goes to the view beside this one
                let key = if self.view == View::Chat {
                    "Tab"
                } else {
                    View::Deck.key()
                };
                more.push(span(" · ", s.dim));
                more.push(span(key, s.bold));
                more.push(span(format!(" {}", View::Deck.name()), s.dim));
            }
            rows.push(clip(more, w));
        }
        rows
    }

    /// The oars of `work` in this frame. They rest where nothing was heard of it for long, and
    /// what nobody is on has none.
    fn oars_of(&self, work: &Work) -> Option<&'static str> {
        match work.rows_on() {
            true => Some(self.oars()),
            false => work.goes().then_some(app::OARS_REST),
        }
    }

    /// Over the work that has not ended: how much of it somebody is on, and how much waits. Where
    /// the rows with the oars had no room, they are here.
    fn heading_of_work(&self, fully: bool, s: Sty) -> Line<'static> {
        let now = &self.underway;
        let working = now.works().filter(|w| w.goes()).count();
        let waiting = now.works().count() - working;
        let mut spans = Vec::new();
        if !fully && now.works().any(Work::rows_on) {
            spans.push(span(format!("{} ", self.oars()), s.bold));
        }
        if working > 0 {
            spans.push(span(self.lang.view.working(&working), s.base));
        }
        if waiting > 0 {
            let gap = if working > 0 { " · " } else { "" };
            let waits = self.lang.panel.waits(&waiting);
            spans.push(span(format!("{gap}{waits}"), s.dim));
        }
        spans.into()
    }

    /// What waits, what failed and was not seen, and the work under each goal, with an empty row
    /// between them. `fully`: with what each piece of work is at.
    fn open_blocks(&self, fully: bool, w: usize, s: Sty) -> Vec<Block> {
        let now = &self.underway;
        let mut parts: Vec<Vec<Block>> = Vec::new();
        if !now.asks.is_empty() {
            let new = self.asks_anew();
            let heading = self.lang.panel.heading(&now.asks.len());
            let heading = span(heading, if new { s.flash } else { s.red });
            let here = (self.view != View::Deck).then(|| View::Deck.key());
            let rows = now.asks.iter().enumerate();
            let mut asks: Vec<Block> = rows
                .map(|(i, a)| a.rows(here.filter(|_| i == 0), w, (self.lang, s)))
                .collect();
            asks[0].rows.insert(0, heading.into());
            parts.push(asks);
        }
        parts.push(now.failures().map(|o| o.row(w, (self.lang, s))).collect());
        let many = now.goals.len() > 1;
        let group = |g: &Group| {
            let goal = g.goal.as_deref();
            let works = g.works.iter().map(|at| {
                let mut block = at.rows(goal, self.oars_of(at), fully, w, (self.lang, s));
                if let Some(whole) = at.task.and_then(|t| self.glints(t)) {
                    // the sign, and the name after it
                    let spans = &mut block.rows[0].spans;
                    if let Some((sign, name)) = spans[0].content.split_once(' ') {
                        let (sign, name) = (format!("{sign} "), span(name.to_owned(), s.base));
                        let lit = self.glint(&name, 0, whole);
                        spans.splice(0..1, std::iter::once(span(sign, s.base)).chain(lit));
                    }
                }
                block
            });
            let mut works: Vec<Block> = works.collect();
            let other = many.then_some(self.lang.panel.other);
            let heading = goal.or(other);
            if let (Some(first), Some(heading)) = (works.first_mut(), heading) {
                let heading = span(fit_title(heading, w), s.dim);
                first.rows.insert(0, heading.into());
            }
            works
        };
        let mut works: Vec<Vec<Block>> = now.goals.iter().map(group).collect();
        if let Some(first) = works.iter_mut().flatten().next() {
            first.rows.insert(0, self.heading_of_work(fully, s));
        }
        parts.extend(works);
        parts.retain(|p| !p.is_empty());
        let mut out = Vec::new();
        for part in parts {
            if !out.is_empty() {
                out.push(Block::bare());
            }
            out.extend(part);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::rc::Rc;

    use ratatui::Terminal;
    use ratatui::backend::{Backend, TestBackend};
    use serde_json::json;
    use theseus_ledger::{CallKey, Grade, Mode, TaskId, TaskStatus, content_hash};

    use super::*;
    use crate::underway::tests::Ship;

    /// An engine that shows a panel or not, with work that waits for a crew to be free.
    #[derive(Clone, Default)]
    struct Plain {
        shows: bool,
        queued: Rc<RefCell<BTreeSet<TaskId>>>,
    }

    impl crate::Bridge for Plain {
        fn submit(&mut self, _: &str) -> crate::Reply {
            Ok(Default::default())
        }
        fn answer_petition(&mut self, _: PetitionId, _: &str) -> crate::Reply {
            Ok(Default::default())
        }
        fn request_correction(&mut self, _: theseus_ledger::EntryId, _: &str) -> crate::Reply {
            Ok(Default::default())
        }
        fn mode(&self) -> Option<Mode> {
            None
        }
        fn panel(&self) -> bool {
            self.shows
        }
        fn queued(&self) -> BTreeSet<TaskId> {
            self.queued.borrow().clone()
        }
    }

    fn drawn(tui: &mut Tui, w: u16, h: u16) -> Buffer {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| tui.render(f)).unwrap();
        term.backend().buffer().clone()
    }

    /// The columns `from..to` of a frame, a line a row, without what is empty at the ends.
    fn part(buf: &Buffer, from: u16, to: u16) -> Vec<String> {
        let row = |y| -> String { (from..to).map(|x| buf[(x, y)].symbol()).collect() };
        let rows = (0..buf.area.height).map(|y| row(y).trim_end().to_owned());
        rows.collect()
    }

    /// The panel of a frame, without the empty rows over and under it.
    fn panel(tui: &mut Tui, w: u16, h: u16) -> Vec<String> {
        let buf = drawn(tui, w, h);
        let from = (w - 88) / 2 + 88;
        let rows = part(&buf, from, w).join("\n");
        rows.trim_matches('\n')
            .split('\n')
            .map(|r| r.strip_prefix("   ").unwrap_or(r).to_owned())
            .collect()
    }

    /// The first two rows: the project, what is said beside it, and the views.
    fn header(tui: &mut Tui, w: u16, h: u16) -> String {
        part(&drawn(tui, w, h), 0, w)[..2].join("\n")
    }

    fn pause() {
        std::thread::sleep(std::time::Duration::from_millis(3));
    }

    /// A talk in which one piece of work asks, one failed, one is done and two are under way.
    fn busy() -> Ship {
        let mut s = Ship::new();
        s.l.say(s.talk, "Write the book", None).unwrap();
        pause();
        let failed = s.task("Print it", "book", None);
        s.ends(s.begins(failed), failed, TaskStatus::Failed);
        pause();
        let done = s.offered("Polish the opening");
        s.ends(s.begins(done), done, TaskStatus::Done);
        let asks = s.task("Write the pasta chapter", "book", None);
        let what = "Do we cover fresh pasta too, or only the dried kind?";
        s.asks(s.begins(asks), what);
        let units = s.task("Give every recipe metric units", "book", None);
        let step = s.script(s.begins(units), "await sh(\"make check\")");
        let args_hash = content_hash(json!(["make check"]).to_string().as_bytes());
        let name = "sh".into();
        let key = CallKey { name, args_hash };
        s.l.commit_intent(step, 1, &key, Grade::Safe).unwrap();
        s.holds(units);
        s.task("Mend the links", "links", None);
        s
    }

    #[test]
    fn beside_the_talk_stands_what_waits_what_failed_what_is_under_way_and_what_ended() {
        let s = busy();
        let mut tui = s.bridge();
        let at = |n: usize| when::clock(&tui.underway.ended[n].at);
        let (done, failed) = (at(0), at(1));
        let whole = [
            "Waiting for you 1",
            "⚑ Do we cover fresh pasta too…",
            "  Write the pasta chapter   F3",
            "",
            &format!("✗ Print it        failed {failed}"),
            "",
            "1 working · 1 waiting",
            "A book of recipes",
            "█ Give every recipe me… <1 min",
            "  │││ Running make check",
            "",
            "No dead links",
            "▒ Mend the links",
            "  setting out",
            "",
            "Ended",
            &format!("░ Polish the opening     {done}"),
        ];
        assert_eq!(panel(&mut tui, 160, 40), whole);
        // it is there from the width on that it needs, on every view, and the header is still
        assert_eq!(panel(&mut tui, 156, 40), whole);
        let still = "world\n Chat   Work   History   Knowledge";
        let plain = |s: String| {
            s.lines()
                .map(str::trim_start)
                .collect::<Vec<_>>()
                .join("\n ")
        };
        assert_eq!(plain(header(&mut tui, 156, 30)), still);
        assert_eq!(
            panel(&mut tui, 155, 40).len(),
            1,
            "one column less, and it is not there"
        );
        assert_eq!(tui.place, Place::Line);
        for view in [View::Deck, View::Log, View::World] {
            tui.go(view);
            assert!(panel(&mut tui, 156, 40).contains(&whole[8].to_owned()));
        }
    }

    #[test]
    fn the_talk_stays_where_it_is_with_a_panel_and_without() {
        let s = busy();
        let mut with = s.bridge();
        let mut without = s.bridge_of(Plain::default());
        for (w, h) in [(156, 24), (160, 40), (201, 45)] {
            let (a, b) = (drawn(&mut with, w, h), drawn(&mut without, w, h));
            let (from, to) = ((w - 88) / 2, (w - 88) / 2 + 88);
            let talk = |buf| {
                let rows = part(buf, 0, to);
                let of = |what| rows.iter().position(|r| r.contains(what)).unwrap();
                rows[of("───") + 1..of("━━━")].to_vec()
            };
            // the line has one row of it
            let (wide, short) = (talk(&a), talk(&b));
            assert_eq!(wide[1..], short[..short.len() - 1], "{w}x{h}");
            assert!(part(&b, to, w).iter().all(String::is_empty), "{w}x{h}");
            assert!(part(&a, 0, from).iter().all(String::is_empty), "{w}x{h}");
        }
    }

    #[test]
    fn a_short_window_drops_what_ended_then_what_work_is_at_and_then_counts_the_rest() {
        let s = busy();
        for n in 0..9 {
            s.task(&format!("Write chapter {n}"), "book", None);
        }
        let mut tui = s.bridge();
        let rows = |h: u16, tui: &mut Tui| panel(tui, 156, h);
        let all = rows(45, &mut tui);
        assert!(all.last().unwrap().contains("Polish the opening"));
        let ended = |rows: &[String]| rows.iter().any(|r| r.contains("Polish"));
        let at = |rows: &[String]| rows.iter().any(|r| r.contains("setting out"));
        // 11 pieces of work of two rows under two goals and a heading, and 6 rows above them
        let some = rows(37, &mut tui);
        assert!(!ended(&some) && at(&some), "{some:#?}");
        let some = rows(26, &mut tui);
        assert!(!ended(&some) && !at(&some), "{some:#?}");
        assert_eq!(some.last().unwrap(), "▒ Mend the links");
        let some = rows(20, &mut tui);
        assert_eq!(some.last().unwrap(), "5 more · Tab Work", "{some:#?}");
        assert_eq!(some[1], "⚑ Do we cover fresh pasta too…");
        tui.go(View::Log);
        assert_eq!(rows(20, &mut tui).last().unwrap(), "5 more · F3 Work");
        tui.go(View::Deck);
        assert_eq!(rows(20, &mut tui).last().unwrap(), "5 more");
    }

    #[test]
    fn what_failed_is_red_until_it_was_seen_and_keeps_its_sign() {
        let s = busy();
        let mut tui = s.bridge();
        let look = |tui: &mut Tui| {
            let buf = drawn(tui, 156, 40);
            let y = (0..40).find(|y| part(&buf, 125, 155)[*y].contains("Print it"));
            let y = y.unwrap() as u16;
            (y, buf[(125, y)].symbol().to_owned(), buf[(125, y)].fg)
        };
        let ink = tui.ink();
        let before = look(&mut tui);
        assert_eq!((before.1.as_str(), before.2), ("✗", ink.thread));
        // standing there is not being seen, and what is done was on the screen in the talk
        assert_eq!(look(&mut tui), before);
        let news = |tui: &Tui| tui.underway.ended.iter().filter(|o| o.news).count();
        assert_eq!(news(&tui), 1);
        let failed = tui.underway.failures().next().unwrap().task;
        tui.go(View::Deck);
        tui.open_work(failed);
        let after = look(&mut tui);
        assert!(after.0 > before.0);
        assert_eq!((after.1.as_str(), after.2), ("✗", ink.dim));
        assert_eq!(news(&tui), 0);
    }

    #[test]
    fn a_question_says_what_its_key_does_where_that_fits() {
        let s = Ship::new();
        s.l.say(s.talk, "Write the book", None).unwrap();
        let asks = s.task("The pasta chapter", "book", None);
        s.asks(s.begins(asks), "Fresh pasta too?");
        let told = panel(&mut s.bridge(), 156, 30);
        let short = [
            "Waiting for you 1",
            "⚑ Fresh pasta too?",
            "  The pasta chapter  F3 answer",
        ];
        assert_eq!(told, short);
        // Korean takes two columns a letter, and nothing sticks out
        let long = s.task(
            "처음 해 보는 사람도 따라 할 수 있는 파스타 장 쓰기",
            "book",
            None,
        );
        s.begins(long);
        let told = panel(&mut s.bridge(), 156, 30);
        assert!(
            told.iter()
                .any(|r| r.starts_with("▒ 처") && r.contains('…')),
            "{told:#?}"
        );
        let wide = |r: &String| width(&r.replace("  ", " ")) <= 60;
        assert!(told.iter().all(wide));
    }

    /// The row above the box, and the one above that.
    fn line(tui: &mut Tui, w: u16, h: u16) -> (String, String) {
        let rows = part(&drawn(tui, w, h), 0, w);
        let top = rows.iter().rposition(|r| r.contains("Talk to Theseus"));
        let top = top.unwrap();
        (
            rows[top - 1].trim().to_owned(),
            rows[top - 2].trim().to_owned(),
        )
    }

    #[test]
    fn where_the_panel_has_no_room_a_line_above_the_box_tells_it_in_short() {
        let s = busy();
        let mut tui = s.bridge();
        let asks = "⚑  Do we cover fresh pasta too, or only the dried kind?";
        let told = [
            (155, format!("{asks}   1 failed   F3 answer")),
            // the title of what asks goes, and what failed and the key stay
            (84, format!("{asks}   1 failed   F3 answer")),
            (
                60,
                "⚑  Do we cover fresh pasta too, …   1 failed   F3 answer".to_owned(),
            ),
            (40, "⚑  Do we cov…   1 failed   F3 answer".to_owned()),
        ];
        for (w, whole) in told {
            let (line, above) = line(&mut tui, w, 40);
            let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!(words(&line), words(&whole), "{w}");
            // it has a row of its own: the talk ends above it as it does above the box
            assert_eq!(above, "│", "{w}");
            let head = header(&mut tui, w, 40);
            assert!(
                !head.contains("needs you") && !head.contains("working"),
                "{head}"
            );
        }
    }

    #[test]
    fn of_a_title_in_the_line_stands_what_has_room() {
        let s = Ship::new();
        s.l.say(s.talk, "Write the book", None).unwrap();
        let long = "처음 해 보는 사람도 따라 할 수 있는 파스타 장 쓰기";
        let asks = s.task(long, "book", None);
        s.asks(s.begins(asks), "Fresh pasta too?");
        let mut tui = s.bridge();
        let mut at = |w| {
            let row = drawn(&mut tui, w, 30);
            let row = part(&row, 0, w)
                .into_iter()
                .find(|r| r.contains("F3 answer"))
                .unwrap();
            row.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .replace(" ", "")
        };
        let whole = format!("⚑Freshpastatoo?·{}F3answer", long.replace(' ', ""));
        assert_eq!(at(100), whole);
        assert!(
            at(64).contains("·처음해보는사람도") && at(64).contains("…F3answer"),
            "{}",
            at(64)
        );
    }

    #[test]
    fn the_line_drops_what_waits_first_and_then_who_works() {
        let mut s = Ship::new();
        s.l.say(s.talk, "Write the book", None).unwrap();
        for title in [
            "Write the soup chapter",
            "Write the bread and pastry chapter",
        ] {
            let work = s.task(title, "book", None);
            s.begins(work);
            s.holds(work);
        }
        s.task("Mend the links", "links", None);
        let mut tui = s.bridge();
        let mut at = |w| line(&mut tui, w, 30).0;
        let lead = "█  Write the bread and pastry chapter · Thinking · <1 min";
        let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(
            words(&at(100)),
            format!("{} 2 working · 1 waiting", words(lead))
        );
        assert_eq!(words(&at(80)), format!("{} 2 working", words(lead)));
        assert_eq!(words(&at(64)), words(lead));
        assert_eq!(at(52), "█  Write the bread and pastry chapter · <1 min");
        assert_eq!(at(40), "█  Write the bread and pas… · <1 min");
    }

    #[test]
    fn a_line_stays_until_an_end_was_seen_and_gives_its_row_back_in_that_frame() {
        let s = Ship::new();
        s.l.say(s.talk, "Write the book", None).unwrap();
        pause();
        let work = s.offered("Write the soup chapter");
        let run = s.begins(work);
        let mut tui = s.bridge();
        assert!(
            line(&mut tui, 100, 30)
                .0
                .starts_with("▒  Write the soup chapter")
        );
        // it ends while they look at something else
        tui.go(View::World);
        s.ends(run, work, TaskStatus::Done);
        tui.refresh();
        assert_eq!(
            line(&mut tui, 100, 30).0,
            "░  Write the soup chapter · done"
        );
        // Work tells it all by itself
        tui.go(View::Deck);
        assert!(!line(&mut tui, 100, 30).0.contains("soup"));
        tui.go(View::Chat);
        assert_eq!(line(&mut tui, 100, 30).0, "│");
        assert_eq!(tui.place, Place::Header);
        let first = drawn(&mut tui, 100, 30);
        assert_eq!(
            first,
            drawn(&mut tui, 100, 30),
            "that is the frame that stays"
        );
    }

    #[test]
    fn a_hidden_panel_leaves_its_place_to_the_line_at_any_width() {
        let s = busy();
        let mut tui = s.bridge_of(Plain::default());
        assert!(line(&mut tui, 200, 40).0.starts_with("⚑  Do we cover"));
        assert_eq!(tui.place, Place::Line);
    }

    #[test]
    fn a_new_talk_says_what_is_under_way_beside_it() {
        let mut s = Ship::new();
        let work = s.task("Write the soup chapter", "book", None);
        s.begins(work);
        s.holds(work);
        let mut tui = s.bridge();
        assert!(tui.at_home());
        let home = part(&drawn(&mut tui, 100, 30), 0, 100).join("\n");
        let told = "█  Write the soup chapter · Thinking · <1 min";
        assert!(home.contains(told), "{home}");
    }

    #[test]
    fn a_long_question_leaves_the_card_its_rows_on_a_small_screen() {
        let s = Ship::new();
        s.l.say(s.talk, "Write the book", None).unwrap();
        let asks = s.task("Write the pasta chapter", "book", None);
        let what = "The notes on fresh pasta say two eggs for each 200 g, the ones on dried pasta \
            say none, and one page says both. Which of them is the chapter to go by, and what is \
            to become of the page that says both?";
        s.asks(s.begins(asks), what);
        let mut tui = s.bridge();
        let rows = part(&drawn(&mut tui, 80, 24), 0, 80);
        let whole = rows
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            whole.contains("the page that says both? │ “Write the pasta chapter” waits"),
            "{rows:#?}"
        );
        assert!(whole.contains("Yes No Something else…"), "{rows:#?}");
        let (line, _) = line(&mut tui, 80, 24);
        assert!(
            line.starts_with("⚑  The notes on fresh pasta say") && line.ends_with("…   F3 answer"),
            "{line}"
        );
    }

    /// The first goal and the work on it have one title. Under the goal it needs no second time.
    #[test]
    fn work_named_like_its_goal_is_named_where_the_goal_is_not() {
        let mut s = Ship::new();
        s.l.say(s.talk, "Write the book", None).unwrap();
        let mut tui = s.bridge();
        let book = s.task("A book of recipes", "book", None);
        let run = s.begins(book);
        s.holds(book);
        tui.refresh();
        let there = |rows: &[String], what: &str| rows.iter().any(|r| r.contains(what));
        let beside = panel(&mut tui, 156, 40);
        assert_eq!(beside[1], "A book of recipes", "{beside:?}");
        assert!(beside[2].starts_with("█ The work on it"), "{beside:?}");
        let narrow = part(&drawn(&mut tui, 100, 30), 0, 100);
        assert!(there(&narrow, "█  A book of recipes · "), "{narrow:#?}");
        s.ends(run, book, TaskStatus::Failed);
        tui.refresh();
        let beside = panel(&mut tui, 156, 40);
        assert!(beside[0].starts_with("✗ A book of rec"), "{beside:?}");
    }

    /// Work that was cut off and goes on by itself, once a crew is free, asks nobody for anything.
    #[test]
    fn work_taken_up_again_waits_its_turn_until_a_crew_is_free() {
        let s = Ship::new();
        s.l.say(s.talk, "Write the book", None).unwrap();
        let soup = s.offered("Write the soup chapter");
        s.begins(soup);
        let engine = Plain {
            shows: true,
            ..Plain::default()
        };
        engine.queued.borrow_mut().insert(soup);
        let mut tui = s.bridge_of(engine.clone());
        // by then it counts as cut off
        std::thread::sleep(std::time::Duration::from_millis(1100));
        tui.refresh();
        let there = |tui: &mut Tui| part(&drawn(tui, 156, 30), 0, 156).join("\n");
        let told = [
            "1 waiting",
            "A book of recipes",
            "▒ Write the soup chapter",
            "  waits its turn",
        ];
        assert_eq!(panel(&mut tui, 156, 30), told);
        let all = there(&mut tui);
        assert!(
            all.contains("↳ Write the soup chapter · waits its turn"),
            "{all}"
        );
        assert!(!all.contains("Continue"), "{all}");

        engine.queued.borrow_mut().clear();
        tui.refresh();
        assert_eq!(panel(&mut tui, 156, 30)[3], "  cut off");
        let all = there(&mut tui);
        assert!(all.contains("│  nobody works on it now"), "{all}");
        assert!(all.contains("│   Continue "), "{all}");
    }

    #[test]
    fn in_korean_the_panel_says_how_long_work_has_been_going_on() {
        let mut tui = busy().bridge();
        tui.lang = Lang::Ko;
        tui.tell_underway(true);
        let works = tui.underway.goals.iter_mut().flat_map(|g| &mut g.works);
        let work = works.filter(|w| w.goes()).last().unwrap();
        work.since = Some(app::now() - 185);
        // a letter of two columns has an empty one behind it in the buffer
        let told = panel(&mut tui, 156, 40).join("\n").replace(' ', "");
        for what in ["1개진행중·1개대기중", "3분째", "끝난작업\n░"] {
            assert!(told.contains(what), "{what}: {told}");
        }
    }

    /// Whether work goes on is seen at a glance, and nothing rows that nobody was heard of.
    #[test]
    fn oars_row_beside_what_a_crew_is_on_and_rest_when_it_went_quiet() {
        let s = busy();
        let mut tui = s.bridge();
        tui.motion = true;
        let rowing = |tui: &mut Tui| {
            let mut seen = BTreeSet::new();
            for _ in 0..12 {
                let rows = panel(tui, 156, 40);
                let at = rows.iter().find(|r| r.contains("Running make check"));
                seen.insert(at.unwrap().clone());
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            seen.len()
        };
        assert_eq!(rowing(&mut tui), 3);
        assert!(tui.oars_shown.get());
        let told = panel(&mut tui, 156, 40);
        let links = told.iter().position(|r| r.contains("Mend the links"));
        assert_eq!(told[links.unwrap() + 1], "  setting out");
        // too few rows for what each is at: the oars are over all of it
        for n in 0..9 {
            s.task(&format!("Write chapter {n}"), "book", None);
        }
        tui.refresh();
        let short = panel(&mut tui, 156, 26);
        let heading = short.iter().find(|r| r.contains("1 working")).unwrap();
        assert!(heading.starts_with(['╲', '│', '╱']), "{short:#?}");

        let works = tui.underway.goals.iter_mut().flat_map(|g| &mut g.works);
        for work in works.filter(|w| w.goes()) {
            work.last = Some(app::now() - 725);
        }
        assert_eq!(rowing(&mut tui), 1);
        assert!(!tui.oars_shown.get(), "a screen at rest is not drawn");
    }

    /// Work in the talk and the same work in the panel are one thing, and it is seen that it goes on.
    #[test]
    fn light_goes_over_the_name_of_work_in_the_talk_and_the_panel_alike() {
        let mut s = Ship::new();
        let task = s.offered("Polish the opening");
        s.begins(task);
        s.holds(task);
        let mut tui = s.bridge();
        tui.mode = art::ColorMode::TrueColor;
        // the colours of the name wherever it stands, from left to right
        let names = |tui: &mut Tui| {
            let buf = drawn(tui, 156, 40);
            let name = "Polish the opening";
            let mut out = Vec::new();
            for y in 0..buf.area.height {
                for x in 0..buf.area.width - name.len() as u16 {
                    let cells = (x..).take(name.len());
                    if cells
                        .clone()
                        .map(|x| buf[(x, y)].symbol())
                        .collect::<String>()
                        == name
                    {
                        out.push(cells.map(|x| buf[(x, y)].fg).collect::<Vec<_>>());
                    }
                }
            }
            out
        };
        let still = names(&mut tui);
        assert!(still.len() >= 2, "in the talk and in the panel");
        let ink = tui.ink().ink;
        assert!(still.iter().flatten().all(|c| *c == ink), "no motion");
        assert!(!tui.glint_shown.get());

        tui.motion = true;
        let (mut seen, mut alike) = (Vec::new(), 0);
        for _ in 0..12 {
            let lit = names(&mut tui);
            alike += usize::from(lit.iter().all(|n| *n == lit[0]));
            if !seen.contains(&lit[0]) {
                seen.push(lit[0].clone());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(seen.len() > 5, "it moves");
        assert_eq!(alike, 12);
        assert!(tui.glint_shown.get());

        // it went quiet: nothing pretends that it goes on
        let works = tui.underway.goals.iter_mut().flat_map(|g| &mut g.works);
        for work in works {
            work.last = Some(app::now() - 725);
        }
        let quiet = names(&mut tui);
        assert!(quiet.iter().flatten().all(|c| *c == ink));
        assert!(!tui.glint_shown.get(), "a screen at rest is not drawn");
    }

    /// What the light alone sends brings the terminal to the frame that would have been laid out,
    /// and the next one that is laid out mends every cell it touched, though ratatui knows of none.
    #[test]
    fn light_that_moves_alone_shows_what_a_whole_frame_would() {
        let mut s = Ship::new();
        let task = s.offered("Polish 다음 opening");
        s.begins(task);
        s.holds(task);
        let mut tui = s.bridge();
        tui.mode = art::ColorMode::TrueColor;
        tui.motion = true;
        let mut term = Terminal::new(TestBackend::new(156, 40)).unwrap();
        let shows = |term: &Terminal<TestBackend>| {
            let cells = term.backend().buffer().content.iter();
            let cells = cells.map(|c| (c.symbol().to_owned(), c.fg, c.bg, c.modifier));
            cells.collect::<Vec<_>>()
        };
        let letters = |shown: &[(String, Color, Color, Modifier)]| {
            let all = shown.iter().map(|(symbol, ..)| symbol.clone());
            all.collect::<Vec<_>>()
        };
        let (mut moved, mut rounds) = (0, 0);
        // the oars keep the time of the clock: a round in which they moved is played again
        'rounds: for first in (0..4000).step_by(20) {
            if rounds == 20 {
                break;
            }
            tui.glint_at = Some(first);
            term.draw(|f| tui.render(f)).unwrap();
            let begun = shows(&term);
            for step in 1..=3 {
                tui.glint_at = Some(first + step * 5);
                assert!(tui.needs_draw());
                if !tui.only_glints() {
                    continue 'rounds;
                }
                let cells = tui.light_moves();
                moved += cells.len();
                let cells = cells.iter().map(|(x, y, c)| (*x, *y, c));
                term.backend_mut().draw(cells).unwrap();
            }
            let alone = shows(&term);
            // as ratatui sees it nothing is another than it was
            tui.glint_at = Some(first);
            term.draw(|f| tui.render(f)).unwrap();
            let mended = shows(&term);
            tui.glint_at = Some(first + 15);
            let mut whole = Terminal::new(TestBackend::new(156, 40)).unwrap();
            whole.draw(|f| tui.render(f)).unwrap();
            let whole = shows(&whole);
            if letters(&whole) != letters(&begun) {
                continue;
            }
            assert!(mended == begun, "{first}: not mended");
            assert!(whole == alone, "{first}: another frame");
            rounds += 1;
        }
        assert_eq!(rounds, 20);
        assert!(moved > 100, "{moved}");
        tui.dirty = true;
        assert!(!tui.only_glints(), "something else changed");
    }

    #[test]
    fn a_long_silence_and_another_day_are_told_as_such() {
        let mut tui = busy().bridge();
        let ago = |minutes: i64| Some(app::now() - 60 * minutes - 5);
        let works = tui.underway.goals.iter_mut().flat_map(|g| &mut g.works);
        let work = works.filter(|w| w.goes()).last().unwrap();
        (work.since, work.last) = (ago(75), ago(12));
        for over in &mut tui.underway.ended {
            over.at = "2026-12-24T12:00:00.000Z".into();
        }
        let told = panel(&mut tui, 156, 40);
        let rows = [
            "✗ Print it       failed Dec 24",
            "█ Give every rec… quiet 12 min",
            "░ Polish the opening    Dec 24",
        ];
        for row in rows {
            assert!(told.iter().any(|r| r == row), "{row}: {told:#?}");
        }
    }
}
