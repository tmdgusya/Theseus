# Development

How Theseus is built and checked. The [README](../README.md) says what it is for, the [reference](reference.md) how to use all of it.

## How it works

Theseus is an autonomous AI agent. You give it a goal, and it works toward that goal inside a **World**: a Markdown knowledge bundle (the Canon) that holds the project's Philosophy, Ontology and goals. The model never calls tools one by one. It writes a TypeScript script, and every host call in that script goes through a journal in SQLite (the Ledger), so a non-idempotent effect never runs twice, even across a crash. Every execution, logbook line and spend row traces back through its Task to the World's Vision. The core protocols are written in TLA+ first, and the real binary's runs are replayed against those specs.

## Build and run

`mise.toml` pins the Rust toolchain (`stable`). The workspace needs Rust 1.100 or later (edition 2024).

```bash
mise install
cargo build                  # the binary is target/debug/theseus
cargo run -p theseus -- --help
```

Try a run without a model provider. The commands below assume `target/debug` is on your `PATH`. A `mock:<file>` model plays canned turns from a JSON file. Each turn lists the scripts the model sends to its one tool, `run`:

```bash
cat > /tmp/turns.json <<'EOF'
[{"run": ["await log.write({ kind: \"note\", text: \"Said hello.\", cites: [\"exec/1\"] });\nreport({ status: \"done\", summary: \"hello\" });"]}]
EOF
theseus run "Say hello" --model mock:/tmp/turns.json
theseus log           # the logbook line the script wrote, signed by the crew role
theseus why exec/1    # the execution, its journal, its spend, its Task and the thread to the Vision
theseus budget        # today's spend by origin, role and model
```

The commands above use the World and the Ledger of the folder you are in; in this repository, the World is Theseus's own design bundle. Change them with `--world` and `--db`.

## Crates

- `theseus`: the binary and its commands, the TUI's `Helm` bridge, `why`, `budget` and logbook printing.
- `theseus-ai`: the provider-agnostic LLM layer. Eleven streaming adapters over one HTTP path and a deterministic `mock`, the model catalog imported from pi (`scripts/import-pi-catalog.py`), and the keyring that stores and refreshes credentials (`spec/Connection.tla`).
- `theseus-loop`: the code-mode agent loop. The model's only tool is `run(code)`. Its semantics are `spec/AgentLoop.tla`.
- `theseus-script`: strips TypeScript types with oxc and runs each execution in a fresh QuickJS runtime, with time and randomness routed through the journal.
- `theseus-host`: the host API registry (one table makes both the functions and the `.d.ts` the model sees), effect grades, the journal protocol, replay, and policy.
- `theseus-shield`: the shield around what is Theseus's own, off until the user turns it on: the one list of what is kept, the two `bwrap` a run's commands go behind, and the checks of the file calls ([design](../world/decisions/2026-12-26-shield-for-crews.md)). Every `git` that Theseus runs in a project goes through `Shield::ours()`.
- `theseus-ledger`: SQLite for executions, journal, runs, Tasks, Petitions, logbook, spend and budgets. Append-only tables are enforced by triggers.
- `theseus-canon`: parses and validates the OKF bundle, follows the Thread up to the Vision, and implements `Canon.tla`'s propose, approve, inscribe and verify.
- `theseus-crew`: roles as Markdown data with least-privilege grants, crew runs that fall back across models, and the swarm dispatcher (`spec/Dispatch.tla`).
- `theseus-tui`: the ratatui bridge and the black-sail art (braille, block, ASCII and silhouette renderers, five palettes).
- `theseus-lang`: what the bridge itself says, in every language it speaks, and which one that is ([below](#what-the-bridge-says)).
- `theseus-pictures`: makes a picture ready to leave the machine: known by its content, written anew without metadata, scaled down where it is too large.
- `theseus-dream`: the sleep scheduler (`spec/Dreaming.tla` transcribed), the dream phases Replay, Abstract and Anticipate, and the morning report.
- `theseus-genesis`: how a World begins: the first goal, three questions, one card, and the World written once the user agrees (`spec/Genesis.tla`).
- `theseus-fantasy`: practice tasks made by faulting one host result of a real execution, admitted only when their oracle discriminates (`spec/Fantasy.tla`).
- `theseus-improve`: self-improvement as an event-sourced store with gates (canary, exam, tests, TLC, auditor), apply, watch, rollback and lineage (`spec/SelfImprove.tla`). It is keel.
- `theseus-night`: one night. It joins dream, fantasy and improve: Rehearse proposes and gates candidates, and Apply lands them once nobody sails.

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
spec/check.sh                 # TLC on all 44 models
spec/trace-check.sh           # the real binary against Journal.tla
spec/logbook-trace-check.sh   # the real binary against Logbook.tla
spec/loop-trace-check.sh      # the real binary against AgentLoop.tla
spec/dispatch-trace-check.sh  # the real binary against Dispatch.tla
scripts/validate-world.py     # the OKF bundle under world/
scripts/import-pi-catalog.py --check  # the bundled models are what pi's release gives
```

The spec scripts need Java and `tla2tools.jar`. Set `TLA2TOOLS` to the jar, or get one with `TLA2TOOLS="$(scripts/fetch-tla.sh)"`.

- `spec/check.sh` model-checks the models of the protocols, and the 4 `*Trace.tla` modules with their sample traces.
- The four trace checks run the real `theseus` binary through scenarios with a crash injected at every event, export what happened as traces, and have TLC replay each trace with the spec's own actions. Every check also keeps a list of known gaps that TLC must keep rejecting. All four lists are empty now. The logbook, loop and dispatch checks each found real bugs, and those bugs are fixed. See [`spec/README.md`](../spec/README.md) for what each one catches.
- Model-based tests tie the Genesis, connection and night specs to the code. A BFS of the Genesis state machine reaches exactly TLC's 580,444 `Genesis.tla` states. The keyring's state machine and the bridge's `/models` flow reach exactly TLC's 26,447 and 80,912 states, edge for edge. A BFS of the dream scheduler reaches exactly TLC's 1,226 `Dreaming.tla` states, with a budget and without one. A model test drives all ten `Fantasy.tla` actions. A 10,000-step refinement test checks the improvement store against `SelfImprove.tla`, and `crates/theseus-improve/mutants.sh` confirms that three planted bugs are caught.
- The tests of the shield need `bwrap` and the right to make user namespaces. Where either is missing they say `skipped:` and why, and check nothing; with `THESEUS_NEEDS_SHIELD=1`, as in CI, they fail instead.
- CI ([`.github/workflows/ci.yml`](../.github/workflows/ci.yml)) runs four jobs on every push: `rust` (fmt, clippy, test), `specs` (`spec/check.sh`), `trace` (all four trace checks), and `world` (`scripts/validate-world.py`). The `rust` job installs Java and tla2tools, because the self-improvement gates in the tests run `spec/check.sh`.

## How smooth the bridge is

One thread of the bridge takes in what comes and draws, and waits for nothing else. Keys, the ledger, what a page shows, the engine and the writing of frames have a thread each (`crates/theseus-tui/src/`: `keys.rs`, `look.rs`, `pages.rs`, `engine.rs`, `screen.rs`), and all of them wake the loop in `lib.rs`. A key that needs the engine, or opens a page of work, is waited for where it was pressed, while the screen goes on and later keys keep their order (`stage.rs`). A key counts for the screen it was pressed on (`aim.rs`).

`examples/smooth.rs` measures it. It plays the real binary in a terminal of its own, on a project, a talk and a ledger made up for it, with a model that it serves itself:

```bash
cargo build --release
cargo run --release -p theseus-tui --example smooth -- target/release/theseus                 # every situation
cargo run --release -p theseus-tui --example smooth -- target/release/theseus talk-3000 crews-typing --size 240x70 --secs 5
```

For each situation it prints the time from a key to the frame that shows it, the whole turn of the drawing thread and what of it went into reading, laying out, comparing and writing, how far frames lie apart, their size, and the CPU used.

While an answer is given, frames a second say little: a model sends some 20 to 60 pieces a second, and a frame that shows nothing new is not drawn. There it prints what a reader sees: the time between two steps of the text ("words apart"), how much each brings ("words a step"), how long after the model sent it a word is on screen ("words behind"), and how long after `Enter` the model was asked. `voice.rs` lets the pieces flow in at one steady speed, so a word waits up to a tenth of a second for the text not to stop.

Say the load with the numbers, and compare two binaries one right after the other. `--room <folder>` puts the ledger on a disk of your choice, and `--slow <bytes>` plays a terminal that takes only so many bytes a second.

What to hold, in a release build at 120x40 with 3,000 messages: a whole turn 4 ms at most in 99 of 100, a key on screen within 8 ms, and nothing drawn at rest. A frame in which only the light moved: 0.1 ms of CPU at most in the middle, and 9 ms from one to the next. While an answer flows: its steps at most 25 ms apart in 99 of 100, no word more than 120 ms behind the model, and the keys as quick as ever, whatever the length of the answer (`streaming-long` has 200 KB of it) and however many crews write. The tests count work and not time, so that they hold on a busy computer: a frame of a long talk may be no more work than one of a short talk, a step of a long answer no more than one of a short answer (`ui/md.rs`), and a look at the ledger may cost only so many steps of SQLite for each message (`table.rs`).

It also prints the CPU time of each thread, the memory, and in how many frames only the light over the names of work moved. `glimmer` plays just that: 4 crews that wait for one long command (in a window 156 columns wide or more, where the panel is).

A bridge that runs already is measured from outside, without starting it anew (Linux):

```bash
cargo run --release -p theseus-tui --example pulse -- $(pgrep -x theseus) --secs 10
```

`THESEUS_FRAMES=<file>` has any bridge write what each turn took; `meter.rs` says what the columns are.

## The random walk over the TUI

A test presses keys nobody would think of (`crates/theseus-tui/src/walk.rs`). It types, pastes and resizes while messages, crews, cards and other windows change what is on the ship. After every step it checks what must always hold, such as: no panic, no half of a wide character, the cursor behind its letter, no typed word lost, Enter only does what is marked on the screen, Esc leads out. Two walks run with the tests: one on a ship made up for it (`crates/theseus-tui/src/walk/ship.rs`), one with the real engine on mock models (`crates/theseus/src/helm/tests/walk.rs`).

The same seed is the same walk. Run more of them, and longer ones, after a change of the TUI:

```bash
WALK_FROM=1000 WALK_SEEDS=500 WALK_STEPS=80 cargo test -p theseus-tui --lib whatever_happens -- --nocapture
WALK_FROM=1000 WALK_SEEDS=100 cargo test -p theseus --bins whatever_happens -- --nocapture
```

A fault ends the run with its seed, the shortest list of steps that shows it, and the screen. To walk such a list again, put the steps in a file, one a line:

```bash
WALK_FROM=113 WALK_FILE=/tmp/steps cargo test -p theseus-tui --lib a_walk_that_was -- --ignored --nocapture
```

When you mend a fault, keep its steps as a test in `crates/theseus-tui/src/walk/found.rs`. When you add something that can be picked or typed, teach the walk about it: what it may do to the ship (`ship.rs`), and what must hold (`Walker::check`).

## What the bridge says

Buttons, hints, notices, errors and every other fixed sentence of the bridge are in one crate, `theseus-lang`, and nowhere else.

To add one, name it in its group in `texts.rs`, as `name` or, with what is put into it, as `name(title, n: usize)`, and write it in `en.rs` and in `ko.rs`; it does not compile until both have it. Then draw it as `self.lang.group.name(&title, n)`, or say it as `Phrase::of(|l| l.group.name(&title, n))` where it goes into an answer of the engine or into a record.

- `texts.rs` names each text and what is put into it. `en.rs` and `ko.rs` are one table of that shape each, so a text that is missing in one language does not compile. Tests of the crate read both tables for a text that is empty, not translated, in another tone, or without something that English tells, and for a button that is too long for a narrow window.
- Something that is drawn asks its language for the words: `lang.act.start_it`, `lang.act.start(title)`.
- What is said before it is known who reads it, such as an answer of the engine or a record in the Ledger, is a `Phrase`: the sentence in every language. `Phrase::of(|l| l.act.stop_it)` makes one, `.is(lang)` reads it, and `.en()` is for logs, the command line and models. A record from before there were languages reads as a `Phrase` that is the same in each.
- Nothing is decided by a text. A button is a `Choice`, a refusal is an enum, and a test that needs the words of a button takes them from the table.
- Names stay as they are in every language: views, commands, modes, settings, pages of the World.
- A particle after something put in depends on how that is read aloud in Korean. `josa.rs` chooses it: `josa::eul(name)` is 을 or 를. Word the sentence so that none is needed where you can.

A new language is a table beside `ko.rs`, a line in `Lang`, in the table how it is told from what people write (`Tells`), and its name in every table.

The random walk of `crates/theseus-tui/src/walk.rs` presses keys in every language, and changes it on the way. It tells when a hint of the footer is pushed out that English has room for, and one walk in which everything written is Korean tells of each word of English that is left on the screen.

## Pictures

`scripts/pictures.py target/release/theseus` makes the pictures of the README again from a binary, in a real terminal. Its first lines say what it needs.

## Not built yet

The design in [`world/`](../world/index.md) is larger than the build. These parts are designed but not built:

- **Keypress presence.** The dream keeper learns you are aboard from console actions (a goal, an answer, a correction) and that you left after five idle minutes, not from every keypress. Crews started by `theseus run`/`theseus dispatch`, or from a second TUI while another process keeps the ship, are not gated by the keeper.
- **The cultivation loop.** There is no Captain state machine (the planned `theseus-captain` crate), and Genesis asks three fixed questions instead of the full conversation in the design. Sense, Orient, Chart, Review and Inscribe do not run on their own. Dispatch runs when you call `theseus dispatch` or `/dispatch`.
- **A Captain that reviews.** Nobody reviews Proposals but you.
- **The Index.** There is no derived SQLite index (graph tables, full-text search, embeddings) and no `theseus reindex`.
- **Host API.** `web.*`, `canon.history`, `model.ask` for crews, and `procedures.*` are not bound. The `guarded` policy exists in `theseus-host`, but no option selects it.
- **Run modes.** There is no `theseus rpc`. `--print` and `--json` are options of `run`, `dispatch` and `resume`.
- **TUI commands.** `/reindex` is not built.
- **Hull mode in the configuration.** `/improve hull auto|sovereign` sets it; the setting `self_improve.hull` is not built.

Each design page in `world/architecture/` has a "Status (build)" section that lists what differs from the build.

## Design

The design documents live in [`world/`](../world/index.md). The directory is an **OKF 0.3 bundle**, in the same format as the World that Theseus builds for each project.

| Area | Documents |
|---|---|
| Philosophy | [Ship of Theseus](../world/philosophy/ship-of-theseus.md) · [Ariadne's Thread](../world/philosophy/ariadnes-thread.md) · [Daedalus' Blueprint](../world/philosophy/daedalus-blueprint.md) · [Charter](../world/philosophy/charter.md) |
| Ontology | [Meta-model](../world/ontology/meta-model.md) · [Relation vocabulary](../world/ontology/relations.md) · [World bundle structure](../world/ontology/world-bundle.md) |
| Architecture | [**Top-level architecture**](../world/architecture/overview.md) ([visualization](architecture.html), [engine](engine.html), [Dreaming](dreaming.html), [Logbook](logbook.html)) · [Knowledge store](../world/architecture/knowledge-store.md) · [Cultivation loop](../world/architecture/cultivation-loop.md) · [Crew Swarm](../world/architecture/crew-swarm.md) · [Conversation](../world/architecture/conversation.md) · [TUI](../world/architecture/tui.md) ([identity](tui.html), [chat mock-up](tui-chat.html)) · [Self-improvement](../world/architecture/self-improvement.md) · [Dreaming](../world/architecture/dreaming.md) · [Fantasy tasks and lineage](../world/architecture/fantasy-tasks.md) · [Logbook](../world/architecture/logbook.md) |
| Foundation | [Formal foundation (TLA+)](../world/architecture/formal-foundation.md) · [`spec/`](../spec/README.md) · [Harness Engine](../world/architecture/harness-engine.md) · [Decision: Rust + provider-agnostic](../world/decisions/2026-12-19-rust-provider-agnostic-harness.md) |
| Open questions | [open-questions](../world/open-questions.md) |

## Key decisions

- **Canon = OKF bundle + git.** Markdown that people and agents read together is the source of truth. The git history is the record of the ship's plank replacements. What is told of the past takes its names from there too (`History::name` and `History::world` in `theseus-canon`), never from the page as it reads today.
- **Ledger = SQLite.** Fast-changing Task, run, journal and spend state stays out of the Canon. It also has what the user decided about a page. A rule holds by that record and not by what its page says (`Rules` in `theseus-genesis`), because whoever can write a file can write a signature too. Nothing but SQLite opens its files: open any path that somebody names with `theseus_ledger::files` and not with `std::fs`, because closing the ledger's file once drops every lock this process has on it. `crates/theseus-ledger/tests/files.rs` finds who forgets.
- **Index = derived data.** Graph edges, full-text search and embeddings can be rebuilt from the Canon at any time. Not built yet.
- **The formal spec is the foundation.** Core protocols are written in TLA+ first, checked with TLC, then implemented. Charter articles are invariants of the spec.
- **Execution is YOLO.** No sandbox, no per-action approval, no confirmation of external actions. Safety comes from a verified skeleton: budgets, abort, and no re-execution of a non-idempotent effect. The user may turn on [a shield](../world/decisions/2026-12-26-shield-for-crews.md) around Theseus's own records, settings and sign-ins; it is off by default and fences nothing else in.
- **The Harness Engine is provider-agnostic.** It is built in Rust and split into layers like pi: `theseus-ai`, then `theseus-loop`, then the binary. The Charter is enforced by policy on every host call.
- **Typed relations live under the OKF extension key `theseus:`.** OKF links carry no type, so an extension key holds them. OKF requires unknown keys to be preserved, so this does not break the standard.
