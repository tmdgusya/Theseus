//! The random walk of `theseus-tui` with the real engine behind the bridge: a mock model answers,
//! offers work and cards, asks and proposes, crews work on it on threads of their own, and the
//! same things must hold. When an answer comes hangs on the machine here, so a seed names what is
//! pressed, not when it is answered.

use std::cell::RefCell;

use theseus_tui::walk::{Call, Dice, Ship, Walker, seeds};

use super::*;

const LINES: [&str; 28] = [
    "/",
    "/help",
    "/models",
    "/new",
    "/stop",
    "/stop task/2",
    "/start task/2",
    "/resume",
    "/dispatch",
    "/budget",
    "/autonomy",
    "/autonomy yolo",
    "/panel off",
    "/panel on",
    "/dream",
    "/genesis Sort the notes",
    "/task Sort the notes",
    "/task",
    "/changes",
    "/open work",
    "/why task/2",
    "/why exec/1",
    "/nothing here",
    "Fix the failing tests",
    "왜 그렇게 했어?",
    "yes",
    "again",
    "what is this?",
];

/// Turns of a model, `n` of them, for the voice or for a crew.
fn play(dice: &mut Dice, n: usize, voice: bool) -> Value {
    let turn = |dice: &mut Dice| {
        let (title, text) = (json!(dice.title()), json!(dice.text()));
        let role = *dice.pick(&["crew", "navigator"]);
        let run = match dice.below(if voice { 7 } else { 8 }) {
            0 if voice => {
                format!("return await thread.propose({{ title: {title}, role: '{role}' }});")
            }
            1 if voice => {
                "await bridge.offer([{ do: 'autonomy.ask' }, { do: 'autonomy.auto' }]);".into()
            }
            2 if voice => "await bridge.offer([{ do: 'dream.now' }]);".into(),
            0 | 1 => format!(
                "return await petition.ask({{ question: {text}, options: [{title}, '8'] }});"
            ),
            2 => format!("return await petition.ask({{ question: {text} }});"),
            3 if !voice => format!("report({{ status: 'done', summary: {text} }});"),
            4 if !voice => format!("report({{ status: 'blocked', summary: {text} }});"),
            5 if !voice => {
                let page = json!(format!(
                    "---\ntype: Note\ntitle: {title}\nstatus: draft\n---\n\n{text}\n"
                ));
                format!(
                    "await canon.propose({{ op: 'create', id: 'notes/{}.md', text: {page} }}, {text});",
                    dice.below(3)
                )
            }
            3 => "throw new Error('8');".into(),
            _ => return json!({ "text": text }),
        };
        json!({ "text": text, "run": [run] })
    };
    (0..n).map(|_| turn(dice)).collect::<Vec<_>>().into()
}

/// Whoever else is on the ship: the clock, and another window on the same records.
struct Outside {
    l: Ledger,
    db: rusqlite::Connection,
    /// The newest row heard of each table that holds words.
    heard: RefCell<[i64; WORDS.len()]>,
    world: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

/// Where the sovereign's words are kept.
const WORDS: [&str; 5] = [
    "SELECT rowid, text FROM talk WHERE kind = 'said' AND rowid > ?1",
    "SELECT rowid, coalesce(answer, '') FROM petitions WHERE ?1 < 0 OR answer IS NOT NULL",
    "SELECT rowid, coalesce(reason, '') FROM proposal_decisions WHERE rowid > ?1",
    "SELECT rowid, concat(event ->> 'goal', event ->> 'text') FROM genesis_events WHERE rowid > ?1",
    "SELECT rowid, title FROM tasks WHERE rowid > ?1",
];

impl Ship for Outside {
    fn stir(&mut self, roll: u64) {
        let dice = &mut Dice::new(roll);
        match dice.below(12) {
            0 => {
                let open = self.l.open_petitions().unwrap_or_default();
                if let Some(p) = open.first() {
                    let _ = self.l.answer(p.id, "no", &json!("no"));
                }
            }
            1 => {
                let _ = self.l.open_conversation("Talk", "world.md");
            }
            2 => write(&self.world, "notes/by-hand.md", &dice.text()),
            _ => thread::sleep(Duration::from_millis(dice.below(60) as u64)),
        }
    }

    /// The engine works on threads of its own.
    fn rests(&self) -> bool {
        false
    }

    fn calls(&mut self) -> Vec<Call> {
        let mut out = Vec::new();
        for (query, from) in WORDS.iter().zip(self.heard.borrow_mut().iter_mut()) {
            // a table that was never needed is not there
            let Ok(mut rows) = self.db.prepare(query) else {
                continue;
            };
            let rows = rows.query_map([*from], |r| Ok((r.get::<_, i64>(0)?, r.get(1)?)));
            for (id, words) in rows.into_iter().flatten().flatten() {
                *from = id.max(*from);
                out.push(Call::Heard(words));
            }
        }
        out
    }
}

fn boarded(seed: u64, korean: bool) -> Walker<Outside> {
    let dice = &mut Dice::new(seed ^ 0x4e13);
    let blank = dice.one_in(4);
    let dir = if blank {
        tempfile::tempdir().unwrap()
    } else {
        let roles = [
            ("theseus", &*plays("voice.json")),
            ("crew", &plays("crew.json")),
        ];
        world(&roles)
    };
    let d = dir.path();
    if korean && !blank {
        let page = |ty: &str, title: &str, more: &str| {
            format!(
                "---\ntype: {ty}\ntitle: {title}\nstatus: stable\ntheseus:\n{more}---\n\n# {title}\n"
            )
        };
        let world = page("World", "노트", "  vision: 노트를 잘 정리해 두기\n");
        write(&d.join("world"), "world.md", &world);
        let up = "  horizon: epoch\n  relations:\n    - {rel: serves, to: ../world.md}\n";
        let goal = page("Goal", "믿을 수 있는 노트", up);
        write(&d.join("world"), "goals/epoch.md", &goal);
        git(d, &["config", "user.name", "지민"]);
        let said = ["-am", "노트를 시작함"];
        git(
            d,
            &[
                "commit",
                "--quiet",
                "--amend",
                "--reset-author",
                said[0],
                said[1],
            ],
        );
    }
    turns(d, "voice.json", play(dice, 40, true));
    turns(d, "crew.json", play(dice, 40, false));
    let model = blank.then(|| format!("mock:{}", d.join("mocks/voice.json").display()));
    let mut helm = helm(d, model, *dice.pick(&Mode::ALL));
    if korean {
        helm.speech.set(Setting::Always(Lang::Ko));
    }
    let l = ledger(d);
    let mut opts = TuiOptions::new(d.join("ledger.db"), d.join("world"), Box::new(helm));
    opts.motion = false;
    opts.project = korean.then(|| "노트".into());
    opts.poll = Duration::from_millis(5);
    let outside = Outside {
        l,
        db: rusqlite::Connection::open(d.join("ledger.db")).unwrap(),
        heard: RefCell::default(),
        world: d.join("world"),
        _dir: dir,
    };
    Walker::new(Tui::new(opts).unwrap(), outside)
}

/// The variables are those of the walk of `theseus-tui`.
#[test]
fn whatever_happens_with_the_real_engine_some_things_always_hold() {
    let number = |name: &str, or: u64| std::env::var(name).map_or(or, |n| n.parse().unwrap());
    let from = number("WALK_FROM", 1);
    let length = number("WALK_STEPS", 40) as usize;
    let taken = seeds(
        from..from + number("WALK_SEEDS", 3),
        length,
        &LINES,
        &|seed| boarded(seed, false),
    );
    println!("{taken} steps of the walks");
}

/// Everything written is Korean, and so is all that the engine says.
#[test]
fn the_real_engine_says_nothing_in_english_on_a_korean_bridge() {
    const LINES: [&str; 40] = [
        "/",
        "/help",
        "/help all",
        "/new",
        "/stop",
        "/stop task/2",
        "/start task/2",
        "/start task/99",
        "/resume",
        "/dispatch",
        "/budget",
        "/autonomy",
        "/autonomy yolo",
        "/autonomy 아무거나",
        "/language",
        "/dream",
        "/dream now",
        "/dream off",
        "/improve",
        "/log",
        "/log seal",
        "/fonts",
        "/later",
        "/later task/2",
        "/tell task/2 더 천천히",
        "/goal",
        "/goal 노트마다 날짜 쓰기",
        "/always 커밋하기 전에 테스트하기",
        "/genesis 노트를 정리해 주세요",
        "/task 노트를 정리해 주세요",
        "/task",
        "/changes",
        "/proposals",
        "/open work",
        "/open rules",
        "/why task/2",
        "/why exec/1",
        "/없는명령",
        "왜 그렇게 했어요?",
        "네",
    ];
    theseus_tui::walk::write_korean();
    let number = |name: &str, or: u64| std::env::var(name).map_or(or, |n| n.parse().unwrap());
    let from = number("WALK_FROM", 1);
    let length = number("WALK_STEPS", 40) as usize;
    let to = from + number("WALK_SEEDS", 3);
    seeds(from..to, length, &LINES, &|seed| boarded(seed, true));
}
