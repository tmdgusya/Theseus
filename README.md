# Theseus

> If every part is replaced, is it still the same ship? (Ship of Theseus)

Theseus is an autonomous AI agent. You give it a goal, and it works toward that goal inside a **World**: a Markdown knowledge bundle (the Canon) that holds the project's Philosophy, Ontology and goals. The model never calls tools one by one. It writes a TypeScript script, and every host call in that script goes through a journal in SQLite (the Ledger), so a non-idempotent effect never runs twice, even across a crash. Every execution, logbook line and spend row traces back through its Task to the World's Vision. The core protocols are written in TLA+ first, and the real binary's runs are replayed against those specs.

## Install

```bash
git clone https://github.com/tmdgusya/Theseus && cd Theseus
./install.sh          # builds and installs theseus into ~/.local/bin; run it again to upgrade
theseus               # opens the bridge (the TUI)
```

`install.sh` also adds the fonts your computer lacks for what Theseus shows, Korean included: D2Coding and Cascadia Mono, at most 5 MB, into your own font folder. `THESEUS_NO_FONTS=1 ./install.sh` leaves your fonts alone. If you see boxes instead of letters, run `theseus fonts`. Over SSH, the fonts belong on the computer you sit at.

If Korean letters stand too far apart in your terminal, `theseus fonts set` shows what mends it and `theseus fonts set --yes` does it; `theseus fonts undo` takes it back. It works in foot, kitty, Ghostty and Alacritty. The bridge offers it too, and changes nothing until you have seen the change and picked it.

Run `theseus` in a project folder, or any folder inside it, and say what you want done. Theseus asks three short questions and starts. Each project has its own World:

- Opening a project writes nothing. Your first goal creates `.theseus/`, which git ignores. Once you agree to what Theseus understood, the World is committed to the branch you are on, in `world/`, or in `theseus-world/` if the project already uses that name for something else.
- The World follows the branch. On a branch without it, Theseus tells you which branch has it.
- Outside git, `world/` becomes a small git repository of its own.
- In your home directory itself, Theseus uses a personal World in `~/.local/share/theseus` (or `$THESEUS_HOME`).

Until a model is connected, the opening screen says so, and `Enter` connects one. You can state and shape a goal without one, but no work starts: see [Connect a model](#connect-a-model).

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

By default the World is `world/` and the Ledger is `.theseus/ledger.sqlite` in the project: the nearest folder with a World, from the current one up to the top of its git repository. From the repository root, the World is Theseus's own design bundle. Change them with `--world` and `--db`.

### Connect a model

Theseus knows the 1,752 chat models of 43 providers that the [pi coding agent](https://github.com/badlogic/pi-mono) supports, plus a local Ollama. Roles ask for the aliases `deep` and `fast`; connecting means giving a provider a credential and an alias a model. On the bridge, `/models` does both: find the provider (once there is a model, pick the alias first), type or paste its key (hidden) or sign in, find the model. It works from any view, also behind a message you have half written, which waits in the box meanwhile. The lower edge of the box always says which models answer: `deep` and `fast`, or the one `--model` names. One that cannot be called is red, with the reason. A message that needs a model waits, and is sent once one is connected.

On the command line:

```bash
theseus login                                       # lists the providers
theseus login anthropic                             # asks for a key, typed hidden
theseus models opus --provider anthropic            # finds a model
theseus model deep anthropic/claude-opus-5-5        # and gives it to an alias
```

- **Keys.** A provider's usual variable works too (`ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, an AWS profile, Google's default credentials, ...). A credential stored by `theseus login` wins over the environment. It is kept in `~/.config/theseus/auth.json`, readable by you alone.
- **Sign-ins.** `theseus login` signs in to `openai-codex` (a ChatGPT plan), `github-copilot`, `kimi-coding`, `meta`, `xai`, `openrouter`, `radius` and `google-ai-ultra` (which needs an OAuth client of your own). The first five present Theseus with an OAuth client made for the vendor's own app, as pi does. Check the vendor's terms before you use one.
- **Not supported.** Claude subscriptions (Anthropic takes an API key here), AWS SSO and assumed roles, and pi's image and classifier models.

`~/.config/theseus/models.toml` holds the aliases, and can add providers and models or change any field of a bundled one:

```toml
[providers.local]
api = "openai-completions"
base_url = "http://localhost:8080/v1"

[providers.local.models."qwen3"]
context_window = 32000
max_output = 8000

[aliases]
deep = "anthropic/claude-opus-5-5"
fast = "local/qwen3"
```

A provider of yours that needs a key names its variable with `api_key_env`.

To cap spend, add a `[budget]` table to `.theseus/config.toml` (beside the Ledger, or pass `--config`). Each cap takes `tokens`, `cost` in USD, or both:

```toml
[budget]
daily = { tokens = 2000000, cost = 20.0 }
task = { cost = 5.0 }
run = { tokens = 400000 }
```

Caps for every project go in `~/.config/theseus/config.toml`. A project's own file overrides them key by key. The daily cap counts each project on its own.

## Commands

Every command takes `--world`, `--db`, `--config` and `--events <file>` (every event as a JSON line). Run `theseus <command> --help` for the rest.

| Command | What it does |
|---|---|
| `theseus tui` | Opens the bridge, as a bare `theseus` on a terminal does: a conversation, its answers drawn as Markdown with the pictures of your project in them, with Goals, Work, History and Knowledge behind it (`Tab`, or `F1` to `F5`). See [The bridge](#the-bridge). |
| `theseus fonts` | Shows whether every character Theseus prints has a font here, and what to set in your terminal. `theseus fonts install` adds the missing ones; `set` brings Korean letters closer together and `undo` takes that back. |
| `theseus say <message>` | One message of the same conversation from the command line, and its answer. `--new` begins a new conversation, `--model` picks the model. |
| `theseus start task/N` | Starts work that Theseus offered in the conversation, and waits for its result. |
| `theseus stop task/N` | Stops one Task that is being worked on, in whatever process, with the commands it runs, and waits until its crew is back. What it had done stays, the other Tasks go on, and nothing takes it up again. |
| `theseus run <goal>` | Creates a Task that serves a Goal (default: the Vision) and runs one crew role on it. `--role`, `--model` (alias, `provider/id` or `mock:<file>`), `--max-turns`, `--json`. |
| `theseus dispatch` | Sends proposed Tasks whose dependencies are done to crews of their roles, at most `--max` (default 4) at once, gated by `--autonomy ask\|pilot\|auto` (or L0, L1, L2; default pilot). |
| `theseus crew [role]` | Lists the roles: what each may call, its models, its turn budget, and where it is defined. |
| `theseus models [filter]` | Lists the models Theseus knows and whether each can be called now. `--provider`, `--ready`, `--json`. |
| `theseus model [alias provider/id]` | Shows the aliases and how they stand, or gives one a model. |
| `theseus login [provider]` | Signs in, or stores an API key (`--key`). Without a provider, lists them. `theseus logout <provider>` forgets what was stored. |
| `theseus petitions` | Lists the Petitions waiting for you, with the answers each one offers. |
| `theseus answer <petition> <text>` | Answers a Petition. The decision goes into the logbook, signed `captain`. |
| `theseus proposals` | Lists the changes to the World that wait for you. |
| `theseus approve <proposal>` | Writes the change into the World as one git commit. Run it again if it could not be written. |
| `theseus reject <proposal> [reason]` | Turns the change down. Nothing in the World changes. |
| `theseus resume` | Continues every run that has not ended, that you did not stop and that no other process is working on, falling back to the next model where a provider failed, and reruns lone executions that crashed or whose Petition was answered. |
| `theseus exec <file>` | Runs a TypeScript file as one execution, outside any run. |
| `theseus why <ref>` | Follows `exec/N`, `exec/N#SEQ`, `petition/N`, `log/N`, `proposal/N` or `offer/N` back to its purpose; `<plank>@vN` (e.g. `procedure/honestSh@v1`) traces an applied plank back through its improvement, gates and rehearsals to the waking runs that motivated it. |
| `theseus budget` | Prints the budgets in force and a day's spend (`--date`) by origin, role and model. |
| `theseus log` | Prints the logbook (`--date`). `theseus log seal --date <YYYY-MM-DD>` seals that day into `<world>/logbook/<date>.md`. |
| `theseus dream now\|off\|on\|status` | Orders the dream keeper: sleep now (and wait for the morning report), stop or resume dreaming, or show its state, pressure and dream budget. If another process keeps the ship, the order goes to it through the ledger. |
| `theseus watch` | Keeps the ship headless: runs the dream keeper and a dispatch round every `--every` seconds (default 600), and takes `theseus dream` orders from other processes. |

## The bridge

Just type. Theseus answers, looks things up and offers work, and nothing starts until you choose "Start it".

- **Ask for anything in your own words**, such as "stop dreaming". It comes on a card, and nothing happens until you pick it. `/` lists the commands, which do the same.
- **A crew's question shows in the talk**, with answers to pick from. Typing never answers it.
- **How much Theseus does without asking** is set with `Shift+Tab`: ask, pilot, auto or yolo. In yolo, work it offers starts by itself; it still waits for your answers, your approvals and your budgets. Yolo covers only what this window's own answers offered; what another window or `theseus say` offered waits for you. To start in one every time, put `autonomy = "auto"` under `[bridge]` in `~/.config/theseus/config.toml`. A project's own file can only make it ask more.
- **Stop work** with "Stop it" under it, `/stop task/N` or `/stop all`. What it had done stays, and nothing takes it up again unless you start it again. `Esc` stops only the answer, and what you have read stays.
- **If Theseus closes while work is under way, that work waits.** It goes on by itself when you open Theseus there again, and a line says which. Work you stopped does not go on.
- **Read more.** `/read <thing>` reads something Theseus knows, `/history <thing>` shows how it changed, and `/why` tells how work came to be. `/budget` shows today's spend and the limits, `/crew` who does the work.
- **To send a picture**, drop its file on the terminal, paste it with `Ctrl+V`, or type its path. Position, camera and other metadata are removed before it is sent. If the model takes no pictures, Theseus says so first and offers another connected model that does. A picture goes along with your next 3 messages too, and Theseus says when that begins and ends.
- **Longer messages.** `Alt+Enter` starts a new line. Pasted text keeps its lines and is never sent by itself.
- **A World file that cannot be read** is named at the top and left out; Theseus opens without it.

## Crates

- `theseus`: the binary and its commands, the TUI's `Helm` bridge, `why`, `budget` and logbook printing.
- `theseus-ai`: the provider-agnostic LLM layer. Eleven streaming adapters over one HTTP path and a deterministic `mock`, the model catalog imported from pi (`scripts/import-pi-catalog.py`), and the keyring that stores and refreshes credentials (`spec/Connection.tla`).
- `theseus-loop`: the code-mode agent loop. The model's only tool is `run(code)`. Its semantics are `spec/AgentLoop.tla`.
- `theseus-script`: strips TypeScript types with oxc and runs each execution in a fresh QuickJS runtime, with time and randomness routed through the journal.
- `theseus-host`: the host API registry (one table makes both the functions and the `.d.ts` the model sees), effect grades, the journal protocol, replay, and policy.
- `theseus-ledger`: SQLite for executions, journal, runs, Tasks, Petitions, logbook, spend and budgets. Append-only tables are enforced by triggers.
- `theseus-canon`: parses and validates the OKF bundle, follows the Thread up to the Vision, and implements `Canon.tla`'s propose, approve, inscribe and verify.
- `theseus-crew`: roles as Markdown data with least-privilege grants, crew runs that fall back across models, and the swarm dispatcher (`spec/Dispatch.tla`).
- `theseus-tui`: the ratatui bridge and the black-sail art (braille, block, ASCII and silhouette renderers, five palettes).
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
spec/check.sh                 # TLC on all 22 models
spec/trace-check.sh           # the real binary against Journal.tla
spec/logbook-trace-check.sh   # the real binary against Logbook.tla
spec/loop-trace-check.sh      # the real binary against AgentLoop.tla
spec/dispatch-trace-check.sh  # the real binary against Dispatch.tla
scripts/validate-world.py     # the OKF bundle under world/
scripts/import-pi-catalog.py --check  # the bundled models are what pi's release gives
```

The spec scripts need Java and `tla2tools.jar`. Set `TLA2TOOLS` to the jar, or get one with `TLA2TOOLS="$(scripts/fetch-tla.sh)"`.

- `spec/check.sh` model-checks 17 models of the protocols, and the 4 `*Trace.tla` modules with their sample traces.
- The four trace checks run the real `theseus` binary through scenarios with a crash injected at every event, export what happened as traces, and have TLC replay each trace with the spec's own actions. Every check also keeps a list of known gaps that TLC must keep rejecting. All four lists are empty now. The logbook, loop and dispatch checks each found real bugs, and those bugs are fixed. See [`spec/README.md`](spec/README.md) for what each one catches.
- Model-based tests tie the Genesis, connection and night specs to the code. A BFS of the Genesis state machine reaches exactly TLC's 43,140 `Genesis.tla` states. The keyring's state machine and the bridge's `/models` flow reach exactly TLC's 26,447 and 80,912 states, edge for edge. A BFS of the dream scheduler reaches exactly TLC's 1,226 `Dreaming.tla` states. A model test drives all ten `Fantasy.tla` actions. A 10,000-step refinement test checks the improvement store against `SelfImprove.tla`, and `crates/theseus-improve/mutants.sh` confirms that three planted bugs are caught.
- CI ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)) runs four jobs on every push: `rust` (fmt, clippy, test), `specs` (`spec/check.sh`), `trace` (all four trace checks), and `world` (`scripts/validate-world.py`). The `rust` job installs Java and tla2tools, because the self-improvement gates in the tests run `spec/check.sh`.

## Not built yet

The design in [`world/`](world/index.md) is larger than the build. These parts are designed but not built:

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

The design documents live in [`world/`](world/index.md). The directory is an **OKF 0.3 bundle**, in the same format as the World that Theseus builds for each project.

| Area | Documents |
|---|---|
| Philosophy | [Ship of Theseus](world/philosophy/ship-of-theseus.md) · [Ariadne's Thread](world/philosophy/ariadnes-thread.md) · [Daedalus' Blueprint](world/philosophy/daedalus-blueprint.md) · [Charter](world/philosophy/charter.md) |
| Ontology | [Meta-model](world/ontology/meta-model.md) · [Relation vocabulary](world/ontology/relations.md) · [World bundle structure](world/ontology/world-bundle.md) |
| Architecture | [**Top-level architecture**](world/architecture/overview.md) ([visualization](docs/architecture.html), [engine](docs/engine.html), [Dreaming](docs/dreaming.html), [Logbook](docs/logbook.html)) · [Knowledge store](world/architecture/knowledge-store.md) · [Cultivation loop](world/architecture/cultivation-loop.md) · [Crew Swarm](world/architecture/crew-swarm.md) · [Conversation](world/architecture/conversation.md) · [TUI](world/architecture/tui.md) ([identity](docs/tui.html), [chat mock-up](docs/tui-chat.html)) · [Self-improvement](world/architecture/self-improvement.md) · [Dreaming](world/architecture/dreaming.md) · [Fantasy tasks and lineage](world/architecture/fantasy-tasks.md) · [Logbook](world/architecture/logbook.md) |
| Foundation | [Formal foundation (TLA+)](world/architecture/formal-foundation.md) · [`spec/`](spec/README.md) · [Harness Engine](world/architecture/harness-engine.md) · [Decision: Rust + provider-agnostic](world/decisions/2026-12-19-rust-provider-agnostic-harness.md) |
| Open questions | [open-questions](world/open-questions.md) |

## Key decisions

- **Canon = OKF bundle + git.** Markdown that people and agents read together is the source of truth. The git history is the record of the ship's plank replacements.
- **Ledger = SQLite.** Fast-changing Task, run, journal and spend state stays out of the Canon.
- **Index = derived data.** Graph edges, full-text search and embeddings can be rebuilt from the Canon at any time. Not built yet.
- **The formal spec is the foundation.** Core protocols are written in TLA+ first, checked with TLC, then implemented. Charter articles are invariants of the spec.
- **Execution is YOLO.** No sandbox, no per-action approval, no confirmation of external actions. Safety comes from a verified skeleton: budgets, abort, and no re-execution of a non-idempotent effect.
- **The Harness Engine is provider-agnostic.** It is built in Rust and split into layers like pi: `theseus-ai`, then `theseus-loop`, then the binary. The Charter is enforced by policy on every host call.
- **Typed relations live under the OKF extension key `theseus:`.** OKF links carry no type, so an extension key holds them. OKF requires unknown keys to be preserved, so this does not break the standard.
