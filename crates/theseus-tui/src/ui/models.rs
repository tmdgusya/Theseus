//! `/models` on the screen (`spec/Connect.tla`), and how the models stand. The flow takes the
//! place of the conversation, and the box is its own while it lasts: what a step asks for is typed
//! there, and what can be picked is listed right above it.

use super::chat::{Field, box_rows, column};
use super::*;
use crate::app::Listed;
use crate::connect::{For, Shown, Step, Way};
use crate::roster;

/// What a step asks of the line in the box.
struct Asks {
    title: String,
    hint: &'static str,
    hidden: bool,
}

/// What helps when the file of models cannot be read.
pub(super) const MEND: &str = "Mend it there and I go on. I never write over a file I can't read.";

/// `why` names the file and the line.
pub(super) fn unreadable(why: &str) -> String {
    format!("✗ I can't read {why}")
}

/// What it thinks with, in at most `room` columns, while nothing is wrong with that. Two models
/// are told apart by what each is for: `deep` and `fast` are names for who sets them.
fn thinks_with(roster: &roster::Roster, room: usize) -> Option<String> {
    let id = |a: &roster::Alias| {
        let model = a.model.as_deref().filter(|_| a.trouble.is_none())?;
        Some(model.split_once('/').map_or(model, |(_, id)| id).to_owned())
    };
    let (deep, fast) = match (&roster.only, roster.aliases.as_slice()) {
        (Some(only), _) => (id(only)?, None),
        (None, [deep, fast, ..]) => (id(deep)?, Some(id(fast)?)),
        (None, [deep]) => (id(deep)?, None),
        (None, []) => return None,
    };
    let alone = format!("thinks with {}", fit(&deep, room.saturating_sub(12)));
    let both = fast.filter(|fast| *fast != deep);
    Some(
        match both.map(|fast| format!("{alone} · {fast} for short jobs")) {
            Some(both) if width(&both) <= room => both,
            _ => alone,
        },
    )
}

impl Tui {
    /// What Enter does while Theseus cannot answer.
    pub(super) fn connects(&self) -> &'static str {
        match self.unread() {
            Some(_) => "see what is wrong",
            None => "connect a model",
        }
    }

    /// What will answer, for the lower edge of the box: the model the bridge was given, else which
    /// `deep` and `fast` are. Quiet, and red with the reason for one that cannot be called now.
    /// While none names a model there is nothing to say: the screen says what to do about that.
    pub(super) fn standing(&self, w: usize, s: Sty) -> Line<'static> {
        let Some(roster) = &self.roster else {
            return Line::default();
        };
        if roster.unread.is_some() {
            let words = span(" ✗ models.toml unreadable ", s.red);
            return clip(vec![words], w.saturating_sub(4));
        }
        if let Some(words) = thinks_with(roster, w.saturating_sub(6)) {
            return Line::from(span(format!(" {words} "), s.dim));
        }
        // ` ✗ deep … · ✗ fast … ` and the troubles share what the names leave
        let room = (w.saturating_sub(24) / 2).clamp(8, 32);
        let mut spans = vec![span(" ", s.dim)];
        let aliases = match &roster.only {
            Some(only) => std::slice::from_ref(only),
            None if roster.aliases.iter().take(2).any(|a| a.model.is_some()) => &roster.aliases[..],
            None => return Line::default(),
        };
        for alias in aliases.iter().take(2) {
            if spans.len() > 1 {
                spans.push(span(" · ", s.dim));
            }
            let model = alias.model.as_deref().unwrap_or_default();
            let id = model.split_once('/').map_or(model, |(_, id)| id);
            let name = match alias.name.as_str() {
                "" => String::new(),
                name => format!("{name} "),
            };
            spans.push(match &alias.trouble {
                None => span(format!("{name}{}", fit(id, room)), s.dim),
                Some(trouble) => {
                    let left = room.saturating_sub(width(trouble) + 1);
                    let id = if left < 8 || id.is_empty() {
                        String::new()
                    } else {
                        format!("{} ", fit(id, left))
                    };
                    span(format!("✗ {name}{id}{trouble}"), s.red)
                }
            });
        }
        spans.push(span(" ", s.dim));
        clip(spans, w.saturating_sub(4))
    }

    /// One step of `/models`: where you are, what the step wants (or why the last one did not
    /// work), the rows to pick from, and the box. Returns the cursor.
    pub(super) fn models(&mut self, buf: &mut Buffer, area: Rect, s: Sty) -> Position {
        let connect = &self.connect;
        let mut asks = asks(&connect.step);
        if self.unread().is_some() && self.listed().is_empty() {
            asks.title = " Models ".into();
            asks.hint = "Nothing to choose from yet";
        }
        let text = if asks.hidden {
            "•".repeat(connect.typed.text.chars().count())
        } else {
            connect.typed.text.clone()
        };
        let cursor = connect.typed.cursor;
        let bh = box_rows(&text, cursor, area) + 2;
        let top = if self.at_home() {
            area.y
        } else {
            self.top(buf, area, s)
        };
        let below = area.y + area.height - 1 - bh;
        let body = Rect {
            y: top,
            height: below - top,
            ..area
        };
        self.step(buf, body, s);
        let field = Field {
            title: &asks.title,
            frame: s.bold,
            joined: false,
            lead: s.red,
            text: &text,
            cursor,
            hint: asks.hint,
            foot: self.standing(
                usize::from(column(area).width).saturating_sub(self.mode_width()),
                s,
            ),
        };
        let at = Rect {
            y: below,
            height: bh,
            ..column(area)
        };
        self.field(buf, at, &field, s)
    }

    /// What stands above the box, down to it.
    fn step(&self, buf: &mut Buffer, body: Rect, s: Sty) {
        let connect = &self.connect;
        let col = column(body);
        let text = Rect {
            x: col.x + 2,
            width: col.width.saturating_sub(4),
            ..body
        };
        let w = usize::from(text.width);
        let h = usize::from(body.height);
        let (at, wants) = place(&connect.step, self.no_model());
        // `true`: from the left edge of the screen
        let mut lines = vec![(
            Line::from(if at.is_empty() {
                vec![span("Models", s.bold)]
            } else {
                vec![span("Models › ", s.dim), span(at, s.bold)]
            }),
            false,
        )];
        let (words, style) = match (&connect.note, self.unread()) {
            (_, Some(why)) => (unreadable(why), s.red),
            (Some(why), _) => (format!("✗ {why}"), s.red),
            (None, _) => (wants, s.dim),
        };
        if !words.is_empty() {
            // where nothing can be picked, all of it has room
            let most = if self.unread().is_some() { h } else { 3 };
            let words = wrap(&words, w).into_iter().take(most);
            lines.extend(words.map(|l| (Line::from(span(l, style)), false)));
        }
        if self.unread().is_some() {
            let help = wrap(MEND, w).into_iter();
            lines.extend(help.map(|l| (Line::from(span(l, s.dim)), false)));
        }
        if let Step::SigningIn { shown, .. } = &connect.step {
            sign_in_lines(&mut lines, shown, usize::from(body.width), w, s);
        }
        let listed = self.listed();
        if listed.is_empty() {
            let words = match &connect.step {
                Step::Aliases | Step::Providers { .. } | Step::Models(_)
                    if self.roster.is_none() =>
                {
                    "Reading the models…"
                }
                Step::Providers { .. } | Step::Models(_) => "Nothing matches",
                _ => "",
            };
            if !words.is_empty() {
                lines.push((Line::from(span(words, s.dim)), false));
            }
        }
        // What the keys act on is never pushed off a short screen by what is above it.
        let rows = listed.len().min(2);
        let cut = lines.len().saturating_sub(h.saturating_sub(rows).max(1));
        lines.drain(1..1 + cut.min(lines.len() - 1));
        let rows = listed.len().min(h.saturating_sub(lines.len()));
        // a blank row before the box where there is room for one
        let blank = usize::from(lines.len() + rows < h);
        let from = body.y + (h - lines.len() - rows - blank) as u16;
        for (y, (line, edge)) in (from..).zip(&lines) {
            let area = if *edge { body } else { text };
            put(
                buf,
                Rect {
                    y,
                    height: 1,
                    ..area
                },
                0,
                line,
            );
        }
        if rows == 0 {
            return;
        }
        // Only the rows around the cursor are drawn, however long the list is.
        let at = connect.pick.min(listed.len() - 1);
        let first = at.saturating_sub(rows - 1);
        let shown: Vec<Row> = (first..)
            .zip(&listed[first..first + rows])
            .map(|(i, l)| (row(*l, &connect.step, w, s), i == at))
            .collect();
        let list_at = Rect {
            y: from + lines.len() as u16,
            height: rows as u16,
            ..text
        };
        list(buf, list_at, &shown, s.row, s);
    }

    /// The keys of `/models` on this step.
    pub(super) fn models_keys(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let listed = self.listed();
        if listed.len() > 1 {
            out.extend(pairs(&[("↑↓", "move")]));
        }
        let enter = match &self.connect.step {
            Step::Settings { .. } => Some("next"),
            Step::Key { .. } => Some("store it"),
            Step::SigningIn { shown, .. } if shown.question.is_some() => Some("answer"),
            _ if !listed.is_empty() => Some("choose"),
            _ => None,
        };
        out.extend(enter.map(|what| ("Enter".to_owned(), what.to_owned())));
        let esc = match self.connect.step {
            Step::SigningIn { .. } | Step::Storing { .. } => "cancel",
            Step::Aliases => "close",
            Step::Providers { .. } if self.no_model() => "close",
            _ => "back",
        };
        out.extend(pairs(&[("Esc", esc)]));
        if let Step::Providers { .. } = self.connect.step
            && !listed.is_empty()
        {
            out.extend(pairs(&[("Tab", "new key or sign-in")]));
        }
        out
    }
}

/// Where a step is in the flow, and what it wants. `first`: there is no model yet, so the two
/// jobs are named only where the model for both is chosen.
fn place(step: &Step, first: bool) -> (String, String) {
    let of = |who: &For| match first {
        true => who.provider.name.clone(),
        false => format!("{} › {}", who.alias, who.provider.name),
    };
    match step {
        Step::Closed => (String::new(), String::new()),
        Step::Aliases => (
            String::new(),
            "Which one gets a model? deep does the thinking, fast the short jobs.".into(),
        ),
        Step::Providers { .. } if first => (
            String::new(),
            "Whose model shall I think with? Pick one you have an account with, or that runs on this machine.".into(),
        ),
        Step::Providers { alias } => (
            alias.clone(),
            "Whose model? Those that are ready come first.".into(),
        ),
        Step::Ways(who) => (
            of(who),
            format!("{} can be reached in two ways.", who.provider.name),
        ),
        Step::Settings { who, .. } => (
            of(who),
            format!("{} needs this beside the key.", who.provider.name),
        ),
        Step::Key { who, .. } => (
            of(who),
            "Type or paste the API key. It stays hidden, and is kept for you alone.".into(),
        ),
        Step::Storing { who, .. } => (of(who), "Storing the key…".into()),
        Step::SigningIn { who, shown, .. } => (
            of(who),
            match (&shown.url, &shown.code) {
                (Some(_), Some(_)) => "Open this page on any device and enter the code.",
                (Some(_), None) => "Open this page in a browser and sign in there.",
                _ if shown.question.is_some() => "",
                _ => "Starting the sign-in…",
            }
            .into(),
        ),
        Step::Models(who) if first => (
            of(who),
            "Which model? It takes both jobs: deep, the thinking, and fast, the short ones. /models can split them later.".into(),
        ),
        Step::Models(who) => (of(who), format!("Which model is `{}`?", who.alias)),
    }
}

fn asks(step: &Step) -> Asks {
    let (title, hint, hidden) = match step {
        Step::Closed | Step::Aliases | Step::Ways(_) => ("Connect a model", "Choose above", false),
        Step::Providers { .. } => ("Find a provider", "Type a part of its name", false),
        Step::Models(_) => ("Find a model", "Type a part of its name", false),
        Step::Settings { who, given } => (
            who.provider.settings[given.len()].as_str(),
            "Type or paste it",
            false,
        ),
        Step::Key { .. } => ("API key", "Type or paste it", true),
        Step::Storing { .. } => ("API key", "Storing it…", false),
        Step::SigningIn { shown, .. } => match &shown.question {
            Some(q) if q.options.is_empty() => ("Your answer", "Type or paste it", q.secret),
            Some(_) => ("Sign in", "Choose above", false),
            None => ("Sign in", "Waiting…", false),
        },
    };
    Asks {
        title: format!(" {title} "),
        hint,
        hidden,
    }
}

/// What a running sign-in has shown. The address starts each of its rows at the left edge of the
/// screen (`true`), so it can be selected whole.
fn sign_in_lines(
    out: &mut Vec<(Line<'static>, bool)>,
    shown: &Shown,
    screen: usize,
    w: usize,
    s: Sty,
) {
    let mut text = |text: &str, max: usize, style: Style| {
        let edge = max == screen;
        let rows = wrap(text, max).into_iter();
        out.extend(rows.map(|l| (Line::from(span(l, style)), edge)));
    };
    if let Some(url) = &shown.url {
        text(url, screen, s.base);
    }
    if let Some(code) = &shown.code {
        text(&format!("code  {code}"), w, s.bold);
    }
    for notice in &shown.notices {
        text(notice, w, s.dim);
    }
    match &shown.question {
        Some(question) => text(&question.message, w, s.base),
        None if shown.url.is_some() => text("Waiting for the sign-in…", w, s.dim),
        None => {}
    }
}

/// `200k`, `1M`: a context window in a few columns.
fn context(tokens: u32) -> String {
    match tokens {
        t if t >= 1_000_000 && t % 1_000_000 < 100_000 => format!("{}M", t / 1_000_000),
        t if t >= 1_000_000 => format!("{:.1}M", f64::from(t) / 1e6),
        t => format!("{}k", t / 1000),
    }
}

/// A model's price as people write it: `$4 / $20`, per million tokens in and out.
fn price(model: &roster::Model) -> String {
    match model.price {
        Some((input, output)) => format!("${input} / ${output}"),
        None => String::new(),
    }
}

/// One row to pick from: the name, then what tells it from the others.
fn row(listed: Listed<'_>, step: &Step, w: usize, s: Sty) -> Line<'static> {
    let name_w = (w / 2).min(40);
    match listed {
        Listed::Alias(alias) => {
            let mut spans = vec![
                span(cell(&alias.name, 8), s.bold),
                span(alias.model.clone().unwrap_or_default(), s.base),
            ];
            if let Some(trouble) = &alias.trouble {
                let gap = if alias.model.is_some() { "  " } else { "" };
                spans.push(span(format!("{gap}✗ {trouble}"), s.red));
            }
            clip(spans, w)
        }
        Listed::Provider(p) => Line::from(vec![
            span(cell(&p.name, name_w), s.base),
            span(
                format!("  {}", fit(&p.standing, w.saturating_sub(name_w + 2))),
                if p.ready { s.base } else { s.dim },
            ),
        ]),
        Listed::Way(way) => {
            let name = match step {
                Step::Ways(who) => who.provider.name.as_str(),
                _ => "",
            };
            Line::from(span(
                match way {
                    Way::SignIn => format!("Sign in to {name}"),
                    Way::Key => "Use an API key".into(),
                },
                s.base,
            ))
        }
        Listed::Model(m) => Line::from(vec![
            span(cell(&m.id, w.saturating_sub(26).min(56)), s.base),
            span(format!("  {:>5}", context(m.context_window)), s.dim),
            span(format!("  {:<16}", fit(&price(m), 16)), s.dim),
        ]),
        Listed::Answer(_, label) => Line::from(span(label.to_owned(), s.base)),
    }
}
