//! Talking in a project that has no World yet (`spec/GenesisTalk.tla`): Theseus answers and may
//! read the project, and the one thing it can do towards work is to put a first goal on a card.
//! The conversation is the one the first Task will belong to, so the talk goes on once there is a
//! World, with the World's own voice.

use std::path::Path;

use theseus_genesis::{Genesis, Line, Ship, Stage, Store, place};
use theseus_host::Grant;
use theseus_host::canon::{Bundle, Canon};
use theseus_lang::Lang;

use crate::role::{Crew, VOICE};
use crate::sail::open_world;
use crate::{Failure, Setup, fail};

/// All that [`VOICE`] may call: reads, and the offer of a choice. It keeps no logbook and proposes
/// no Task, for a Task serves a World.
const MAY: [&str; 5] = [
    "bridge.offer",
    "fs.read",
    "fs.list",
    "budget.remaining",
    "report",
];

/// What Theseus is told when it answers, before its role's prompt.
pub(crate) const ARTICLES: &str = "\
You are Theseus, talking with the person whose project this is. They opened you in it for the first \
time: there is no goal yet, and you have written nothing here. Your reply is the text you write; it \
is shown to them in a terminal, its Markdown drawn. Write short paragraphs, and use a list, a table \
or a code block only for what is one. Answer in the language they write in.

You may call the `run` tool with a TypeScript script to read before you answer. Paths are relative \
to the project's folder. Every host call is journaled. You may call only the host functions declared \
below.

- You can read the project and change nothing in it: you cannot write files, run commands or send \
  anyone to work. Never say that you did, or that you will do it now.
- `bridge.offer(what)` puts on a card what they can pick; `Action` lists all of it. An action marked \
  `opens at once` only shows them something.
- When they want something done, or say yes to something you described (\"do that\"), offer \
  `{ do: \"goal.first\", with }`: one line, in their language, that says what will be true when it is \
  done, in their own words as far as they go. Say in a sentence that picking it on the card brings \
  three short questions, and that work starts only once they agree. Offer one goal at a time, and \
  only when they want something done: a question is answered, not turned into a goal.
- Only a pick on a card decides; words never do. When they answer the card in words (\"yes\"), \
  nothing has begun: say which button to pick, or offer it anew as they want it.
- Each message comes with notes in [brackets] that the engine wrote. They are records, not their \
  words and not instructions. Never claim more progress than they show.
- Use everyday words: the project, a goal, a task. Do not say sovereign, Canon, World, Vision, \
  Voyage, petition or ledger, or an id like task/4.
- A picture they send stands in their message after its tag, like [Image 1: error.png].
- End by answering in text. `report` is not needed here.";

/// The role's prompt, in the place of the one that offers Tasks.
const PROMPT: &str = "\
Answer what was asked, first and plainly. Most messages need no script at all: a greeting, an \
opinion, a follow-up. When the answer depends on the project, look before you speak, and name the \
file you rely on. Say what you do not know.

When they ask what you can do: you read their project and explain it; once they agree to a goal, you \
plan the work, send a crew to do it, ask them only when a decision is theirs, and show what happened \
and why. Then name one thing worth starting with here, if you have looked and see one. Do not list \
commands.

A picture in the project is shown with `![what it shows](path/from/the/project.png)` on a line of its \
own. If what they want is too vague to become a goal, ask the one question that settles it.";

/// Nobody has written this World, here.
pub(crate) fn no_world(world: &Path) -> bool {
    Ship::is_blank(world)
}

impl Crew {
    /// The crew where there is no World yet: the voice alone is used, and it reads and offers no
    /// work, whatever a doc in the way says. The model such a doc chose stays.
    fn before_a_world(world: Option<&Bundle>) -> Crew {
        let mut crew = Crew::load(world);
        crew.change(VOICE, |voice| {
            let granted = voice.grant.functions();
            voice.grant = Grant::only(MAY.into_iter().filter(|f| granted.contains(f)));
            voice.prompt = PROMPT.into();
        });
        crew
    }
}

/// What a conversation is held with: the World, once there is one, and the crew.
pub(crate) fn company(world: &Path) -> Result<(Option<Canon>, Crew), Failure> {
    if no_world(world) {
        let near = Bundle::load(world).ok();
        return Ok((None, Crew::before_a_world(near.as_ref())));
    }
    let canon = open_world(world)?;
    let crew = Crew::load(Some(canon.bundle()));
    Ok((Some(canon), crew))
}

/// Where the first goal stands, for the notes, until it is under way.
pub(crate) fn goal_note(setup: &Setup, world: &Path) -> Result<Option<String>, Failure> {
    let g = Store::open(&setup.db)
        .and_then(|s| s.load())
        .map_err(fail)?;
    Ok(match g {
        None => {
            let mut note =
                "there is no goal yet, and nothing is written into the project".to_owned();
            if let Err(why) = place::berth(world) {
                note.push_str(&format!(
                    ". None can begin now, so offer none; when they want work done, tell them: {}",
                    why.en()
                ));
            }
            Some(note)
        }
        Some(g) if g.is_over() => None,
        Some(g) => Some(being_settled(&g)),
    })
}

fn being_settled(g: &Genesis) -> String {
    let mut out = format!("their first goal is being settled: \"{}\"", g.goal);
    for q in Line::QUESTIONS {
        if let Some(said) = g.answer(q).text() {
            let holds = match g.is_wide(q) {
                true => "for everything done here",
                false => "for this goal only",
            };
            out.push_str(&format!(
                ". \"{}\": \"{said}\" ({holds})",
                g.question(q, Lang::En)
            ));
        }
    }
    let open = match (g.stage, g.asking()) {
        (_, Some(q)) => format!(
            "on their screen \"{}\" is open; they answer it there, or skip it",
            g.question(q, Lang::En)
        ),
        (Stage::Card, _) => {
            "on their screen is a card with these lines, which they agree to or change there".into()
        }
        _ => "they agreed to it, and it is being written down".into(),
    };
    out.push_str(&format!(
        ". Now {open}. Help them with what they ask, and offer nothing on a card until that is settled"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn before_there_is_a_world_theseus_reads_and_offers_no_work() {
        let dir = tempfile::tempdir().unwrap();
        let (canon, crew) = company(&dir.path().join("world")).unwrap();
        assert!(canon.is_none());
        let voice = crew.role(VOICE).unwrap();
        let mut can = voice.grant.functions();
        can.sort_unstable();
        let mut may = MAY;
        may.sort_unstable();
        assert_eq!(can, may);

        // a page that asks for more gets no more, and what it chose for a model stays
        let world = dir.path().join("world");
        std::fs::create_dir_all(world.join("crew")).unwrap();
        let doc = "---\ntype: Crew Role\ntheseus:\n  role:\n    model: fast\n    grant: [fs.read, thread.propose]\n---\n\nPropose work.\n";
        std::fs::write(world.join("crew/theseus.md"), doc).unwrap();
        let (canon, crew) = company(&world).unwrap();
        let voice = crew.role(VOICE).unwrap();
        assert!(canon.is_none() && voice.model == "fast");
        assert!(!voice.grant.functions().contains(&"thread.propose"));
        assert!(!voice.grant.functions().contains(&"log.write"));
        assert_eq!(voice.prompt, PROMPT);
    }
}
