//! Pages that open over a view to be read: a concept's text, its history, a diff, a plank's
//! lineage. They lie on each other, so Esc goes back the way one came, down to the view. Drawn
//! in `ui/sheet.rs`.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use theseus_canon::{Commit, Commits, Concept, ConceptId, Diff};

use theseus_ledger::TaskId;

use crate::Reply;
use crate::app::{Tui, View, WorldKey};
use crate::behind::Behind;
use crate::changed::Seen;
use crate::git::Read;
use crate::reader::Cite;
use crate::why;

/// The commands these pages answer, as the list `/` opens shows them.
pub(crate) const COMMANDS: [(&str, &str); 5] = [
    (
        "/changes",
        "Show which files the last work changed, line by line",
    ),
    (
        "/changes ",
        "The same for other work, such as /changes task/4",
    ),
    (
        "/talk ",
        "Show the talk that work came from, such as /talk task/4",
    ),
    (
        "/read ",
        "Read something Theseus knows, such as /read charter",
    ),
    (
        "/history",
        "Show how something Theseus knows has changed, such as /history charter",
    ),
];

/// Something a thread is fetching.
pub(crate) enum Loaded<T> {
    Reading,
    Ready(T),
    Failed(String),
}

impl<T> From<Result<T, String>> for Loaded<T> {
    fn from(read: Result<T, String>) -> Loaded<T> {
        match read {
            Ok(t) => Loaded::Ready(t),
            Err(e) => Loaded::Failed(e),
        }
    }
}

pub(crate) enum Page {
    /// A concept, whole, and which of what it goes with is picked.
    Concept { id: String, rel: Option<usize> },
    /// The commits that changed a concept.
    History {
        id: ConceptId,
        commits: Loaded<Commits>,
        /// The commit under the cursor.
        at: usize,
    },
    Diff {
        commit: Commit,
        /// The concept whose part of the commit this is; `None`: all it changed in the World.
        of: Option<ConceptId>,
        text: Loaded<Diff>,
    },
    /// Why a record is there: its story, then the records behind it.
    Why(Cite),
    /// A piece of work, as it goes (`session.rs`).
    Work(TaskId),
    /// The talk that a piece of work came from (`behind.rs`).
    Talk(Box<Behind>),
    /// The files that work changed.
    Changes { task: TaskId, seen: Seen },
    /// Where a plank came from.
    Lineage { plank: String, text: String },
}

pub(crate) struct Sheet {
    pub page: Page,
    /// The first row on screen.
    pub top: usize,
    /// How many rows the last frame had, and had room for.
    pub rows: usize,
    pub height: usize,
}

/// The open pages, the last on top, and the view they are open on.
#[derive(Default)]
pub(crate) struct Sheets {
    on: Option<View>,
    pages: Vec<Sheet>,
    /// They were opened from the talk by a choice there, so closing the last goes back to it.
    from_talk: bool,
    /// They were asked for in the talk, by a choice or in words: gone once another view is up.
    passing: bool,
}

impl Sheets {
    /// The pieces of work among the open pages.
    pub(crate) fn open_work(&self) -> Vec<TaskId> {
        let work = |s: &Sheet| match s.page {
            Page::Work(task) => Some(task),
            _ => None,
        };
        self.pages.iter().filter_map(work).collect()
    }
}

impl Tui {
    /// The page being read, when the view it was opened on is on screen.
    pub(crate) fn sheet(&self) -> Option<&Sheet> {
        self.sheets
            .pages
            .last()
            .filter(|_| self.sheets.on == Some(self.view))
    }

    pub(crate) fn sheet_mut(&mut self) -> Option<&mut Sheet> {
        let here = self.sheets.on == Some(self.view);
        self.sheets.pages.last_mut().filter(|_| here)
    }

    pub(crate) fn pages_open(&self) -> usize {
        self.sheet().map_or(0, |_| self.sheets.pages.len())
    }

    /// Puts `page` on top of the pages open on this view.
    pub(crate) fn open_page(&mut self, page: Page) {
        if self.sheets.on != Some(self.view) {
            self.close_pages();
            self.sheets.on = Some(self.view);
        }
        self.sheets.pages.push(Sheet {
            page,
            top: 0,
            rows: 0,
            height: 0,
        });
    }

    /// The open pages were asked for in the talk.
    pub(crate) fn pages_of_the_talk(&mut self) {
        self.sheets.from_talk = !self.sheets.pages.is_empty();
    }

    /// The open pages were asked for in the talk by a typed line: `Esc` shows what they are about.
    pub(crate) fn passing_pages(&mut self) {
        self.sheets.passing = !self.sheets.pages.is_empty();
    }

    pub(crate) fn close_passing_pages(&mut self) {
        if self.sheets.passing {
            self.close_pages();
        }
    }

    pub(crate) fn close_pages(&mut self) {
        self.sheets = Sheets::default();
    }

    pub(crate) fn read_concept(&mut self, id: String) {
        self.open_page(Page::Concept { id, rel: None });
    }

    pub(crate) fn read_why(&mut self, cite: Cite) {
        self.open_page(Page::Why(cite));
    }

    pub(crate) fn read_diff(&mut self, commit: Commit, of: Option<ConceptId>) {
        // a concept's part of a commit is the files that were the concept
        let paths = of.as_ref().map_or_else(Vec::new, |_| commit.paths.clone());
        self.git.diff(commit.hash.clone(), paths);
        self.open_page(Page::Diff {
            commit,
            of,
            text: Loaded::Reading,
        });
    }

    /// Hands a page what it waited for. When the page was closed meanwhile, nobody misses it.
    pub(crate) fn page_read(&mut self, read: Read) {
        let mut pages = self.sheets.pages.iter_mut().map(|s| &mut s.page);
        match read {
            Read::Commits(of, read) => {
                let page = pages.find_map(|p| match p {
                    Page::History { id, commits, .. } if *id == of => Some(commits),
                    _ => None,
                });
                if let Some(commits) = page {
                    *commits = read.into();
                }
            }
            Read::Diff(hash, read) => {
                let page = pages.find_map(|p| match p {
                    Page::Diff { commit, text, .. } if commit.hash == hash => Some(text),
                    _ => None,
                });
                if let Some(text) = page {
                    *text = read.into();
                }
            }
        }
    }

    /// The keys of the page being read. `false`: there is none, and the key is the view's.
    pub(crate) fn sheet_key(&mut self, k: KeyEvent) -> bool {
        if let Some(task) = self.work_open() {
            if !self.session_key(task, k) {
                self.back();
            }
            return true;
        }
        if self.concept_key(k) {
            return true;
        }
        let Some(sheet) = self.sheet_mut() else {
            return false;
        };
        let page = sheet.height.saturating_sub(2).max(1);
        let last = sheet.rows.saturating_sub(sheet.height);
        if let Page::History { id, commits, at } = &mut sheet.page
            && let Loaded::Ready(c) = commits
            && !c.list.is_empty()
        {
            let end = c.list.len() - 1;
            *at = match k.code {
                KeyCode::Up => at.saturating_sub(1),
                KeyCode::Down => (*at + 1).min(end),
                KeyCode::PageUp => at.saturating_sub(page),
                KeyCode::PageDown => (*at + page).min(end),
                KeyCode::Home => 0,
                KeyCode::End => end,
                KeyCode::Enter | KeyCode::Right => {
                    let (commit, id) = (c.list[*at].clone(), id.clone());
                    self.read_diff(commit, Some(id));
                    return true;
                }
                _ => *at,
            };
        }
        let to = match k.code {
            KeyCode::Up => sheet.top.saturating_sub(1),
            KeyCode::Down => sheet.top + 1,
            KeyCode::PageUp => sheet.top.saturating_sub(page),
            KeyCode::PageDown => sheet.top + page,
            KeyCode::Home => 0,
            KeyCode::End => last,
            KeyCode::Esc | KeyCode::Left => {
                self.back();
                return true;
            }
            _ => return true,
        };
        sheet.top = to.min(last);
        self.talk_goes_on(k);
        true
    }

    /// ← and → on the page of a concept pick one of those it goes with, Enter opens it over this
    /// page, and Esc lets go of it. `false`: the key is not about them.
    fn concept_key(&mut self, k: KeyEvent) -> bool {
        let Some(Page::Concept { id, rel }) = self.sheet().map(|s| &s.page) else {
            return false;
        };
        let (rel, with) = (*rel, self.relations(id));
        let to = match (k.code, rel) {
            (KeyCode::Right, _) if !with.is_empty() => {
                Some(rel.map_or(0, |r| (r + 1).min(with.len() - 1)))
            }
            (KeyCode::Left, Some(r)) => Some(r.saturating_sub(1)),
            (KeyCode::Enter, Some(r)) => {
                match with.get(r) {
                    Some((_, to, _)) if self.bundle.read(to).is_some() => {
                        self.read_concept(to.clone());
                    }
                    Some((_, to, _)) => {
                        let said = format!("{to} is not written down here: nothing to open");
                        self.notice = Some((said, false));
                    }
                    None => {}
                }
                return true;
            }
            (KeyCode::Left | KeyCode::Right | KeyCode::Enter, _) => return true,
            (_, Some(_)) => None,
            _ => return false,
        };
        if let Some(Page::Concept { rel, .. }) = self.sheet_mut().map(|s| &mut s.page) {
            *rel = to;
        }
        matches!(k.code, KeyCode::Left | KeyCode::Right | KeyCode::Esc)
    }

    /// Closes the page on top; from the last one of those the talk opened, back to it.
    fn back(&mut self) {
        self.sheets.pages.pop();
        if self.sheets.pages.is_empty() && std::mem::take(&mut self.sheets.from_talk) {
            self.go(View::Chat);
        }
    }

    /// `/read`, `/history`, `/talk` and `/changes`, typed on the view `from`; `None` when `line` is none.
    pub(crate) fn page_command(&mut self, line: &str, from: View) -> Option<Reply> {
        let (verb, arg) = line.split_once(' ').unwrap_or((line, ""));
        if verb == "/changes" {
            return Some(self.open_changes(arg.trim()));
        }
        if verb == "/talk" {
            return Some(self.open_talk(arg.trim()));
        }
        let read = match verb {
            "/read" => true,
            "/history" => false,
            _ => return None,
        };
        Some(self.open_concept(read, arg.trim(), from))
    }

    /// Opens the text of the concept `arg` names, or its history. Without a name it is the one
    /// chosen on `from`, or else in the World.
    fn open_concept(&mut self, read: bool, arg: &str, from: View) -> Reply {
        let verb = if read { "/read" } else { "/history" };
        if self.is_blank() {
            return Err("nothing is written here yet; say what you want first".into());
        }
        self.refresh();
        let id = if arg.is_empty() {
            let goal = self.deck.filter(|_| from == View::Deck);
            let chosen = match &self.world.at {
                Some(WorldKey::Concept(id)) => Some(id.clone()),
                _ => None,
            };
            let chosen = goal.and_then(|row| self.goal_of(row)).or(chosen);
            chosen.ok_or_else(|| format!("say what, such as {verb} charter, or choose it first"))?
        } else {
            match self.concept_named(arg)? {
                Some(id) => id,
                None if read => {
                    return Err(format!("nothing called {arg} is in this World"));
                }
                // it may have been there once: git knows
                None if arg.ends_with(".md") => arg.to_owned(),
                None => format!("{arg}.md"),
            }
        };
        if read {
            self.close_pages();
            self.view = View::World;
            self.go_to_concept(&id);
            self.read_concept(id);
            return Ok(String::new());
        }
        let id = ConceptId::new(&id).map_err(|e| e.to_string())?;
        if !self.git.kept() {
            return Err(
                "this World is not in a git repository, so nothing remembers how it changed".into(),
            );
        }
        self.close_pages();
        self.view = View::World;
        if self.bundle.read(id.as_str()).is_some() {
            self.go_to_concept(id.as_str());
        }
        self.git.commits(id.clone());
        self.open_page(Page::History {
            id,
            commits: Loaded::Reading,
            at: 0,
        });
        Ok(String::new())
    }

    /// The concept `name` names: its path, with or without `.md` or the World's own folder in
    /// front, its file name, or its title, or a part of one title alone. An error when it could be
    /// several.
    pub(crate) fn concept_named(&self, name: &str) -> Result<Option<String>, String> {
        let root = self.bundle.root().file_name();
        let folder = root.map_or_else(String::new, |n| format!("{}/", n.to_string_lossy()));
        let path = name.strip_prefix("./").unwrap_or(name);
        let inner = path.strip_prefix(&folder).unwrap_or(path);
        for p in [path, inner] {
            for p in [p.to_owned(), format!("{p}.md")] {
                if self.bundle.read(&p).is_some() {
                    return Ok(Some(p));
                }
            }
        }
        let name = name.to_lowercase();
        let title = |c: &Concept| why::title(c).to_lowercase();
        let file = |c: &Concept| c.id.file_name().trim_end_matches(".md").to_lowercase();
        // `The Charter — six articles` is called The Charter
        let short = |c: &Concept| title(c).split(" — ").next().unwrap_or("").to_owned();
        let calls: [&dyn Fn(&Concept) -> bool; 3] = [
            &|c| title(c) == name || short(c) == name,
            &|c| file(c) == name,
            &|c| title(c).contains(&name),
        ];
        for called in calls {
            let found: Vec<&Concept> = self.bundle.concepts().filter(|c| called(c)).collect();
            match found.as_slice() {
                [] => {}
                [one] => return Ok(Some(one.id.to_string())),
                many => {
                    let ids: Vec<&str> = many.iter().take(6).map(|c| c.id.as_str()).collect();
                    let more = if many.len() > ids.len() { ", …" } else { "" };
                    return Err(format!(
                        "{name} could be several things; name one: {}{more}",
                        ids.join(", ")
                    ));
                }
            }
        }
        Ok(None)
    }

    /// Where a record came from that the engine keeps and the TUI cannot read by itself: a
    /// plank. `None`: `target` names no such thing.
    pub(crate) fn lineage(&mut self, target: &str) -> Option<Reply> {
        let of = target.to_owned();
        let text = match self.ask_engine(move |b| b.trace(&of))?? {
            Ok(text) => text,
            Err(e) => return Some(Err(e)),
        };
        self.close_pages();
        self.view = View::Log;
        self.open_page(Page::Lineage {
            plank: target.to_owned(),
            text,
        });
        Some(Ok(String::new()))
    }
}
