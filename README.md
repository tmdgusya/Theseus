# Theseus

> If every part is replaced, is it still the same ship? — Ship of Theseus

Theseus is an autonomous AI agent. It takes the user's goal, builds a **World** for it, sets up the **Philosophy** that holds that World up,
and grows an **Ontology** on top.
Theseus builds the project in constant exchange with this knowledge. It keeps creating and tracking short- and long-term goals,
and hands work to agents (the Crew) that it launches as a swarm.
The user talks to Theseus through a TUI, watches the World grow, and shapes it with Theseus.

## Current stage: designing the worldview

Before writing code, Theseus settles its own worldview.
The design documents live in [`world/`](world/index.md). This directory is itself an **OKF 0.3 bundle**,
in the same format as the World that Theseus will build for each project.

| Area | Documents |
|---|---|
| Philosophy | [Ship of Theseus](world/philosophy/ship-of-theseus.md) · [Ariadne's Thread](world/philosophy/ariadnes-thread.md) · [Daedalus' Blueprint](world/philosophy/daedalus-blueprint.md) · [Charter](world/philosophy/charter.md) |
| Ontology | [Meta-model](world/ontology/meta-model.md) · [Relation vocabulary](world/ontology/relations.md) · [World bundle structure](world/ontology/world-bundle.md) |
| Architecture | [**Top-level architecture**](world/architecture/overview.md) ([visualization](docs/architecture.html), [engine](docs/engine.html), [Dreaming](docs/dreaming.html), [Logbook](docs/logbook.html)) · [Knowledge store](world/architecture/knowledge-store.md) · [Cultivation loop](world/architecture/cultivation-loop.md) · [Crew Swarm](world/architecture/crew-swarm.md) · [TUI](world/architecture/tui.md) ([design mock-up](docs/tui.html)) · [Self-improvement](world/architecture/self-improvement.md) · [Dreaming](world/architecture/dreaming.md) · [Fantasy tasks and lineage](world/architecture/fantasy-tasks.md) · [Logbook](world/architecture/logbook.md) |
| Foundation | [Formal foundation (TLA+)](world/architecture/formal-foundation.md) · [`spec/`](spec/README.md) · [Harness Engine](world/architecture/harness-engine.md) · [Decision: Rust + provider-agnostic](world/decisions/2026-12-19-rust-provider-agnostic-harness.md) |
| Open questions | [open-questions](world/open-questions.md) |

## Key decisions

- **Canon = OKF bundle + git.** Markdown that people and agents read together is the source of truth. The git history becomes the record of the ship's plank replacements.
- **Ledger = SQLite.** Fast-changing task, run, and event state stays out of Canon.
- **Index = derived data.** Graph edges, full-text search, and embeddings can be rebuilt from Canon at any time.
- **The formal spec is the foundation.** Core protocols are written in TLA+ first, checked with TLC, then implemented. Charter articles are invariants of the spec.
- **Execution is YOLO.** No sandbox, no per-action approval, no confirmation of external actions. Safety comes from a formally verified skeleton (budget, abort, no re-execution). For users who want confirmations there is a `guarded` mode.
- **The Harness Engine is provider-agnostic.** It is built directly in Rust and split into `ai → agent → app` layers, like pi. The Charter is enforced through hooks.
- **Typed relations live under the OKF extension key `theseus:`.** OKF links carry no type, so an extension key is used. OKF requires unknown keys to be preserved, so this does not break the standard.
