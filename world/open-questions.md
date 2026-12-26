---
type: Open Questions
title: Open Questions
description: What is not yet decided at the worldview stage. These must be answered before moving on to implementation.
status: draft
tags: [decisions-pending]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
---

# Open Questions

| # | Question | Current leaning |
|---|---|---|
| ~~Q1~~ | ~~Implementation language and LLM backend~~ | **Resolved**: Rust + a provider-agnostic in-house harness → [Decision](decisions/2026-12-19-rust-provider-agnostic-harness.md) |
| ~~Q2~~ | ~~Is one World = one git repository?~~ | **Resolved**: one World per project folder, in `world/` inside its repository → [Decision](decisions/2026-12-25-world-per-project.md) (details in draft) |
| Q3 | **When to add formal reasoning.** When should the OWL/SHACL projection be attached? | Leave it out at first. First check whether our own implementation of Kind constraint checks is enough |
| Q4 | **Relations between Worlds.** Should Worlds be able to share or reference each other's concepts? (e.g. every project inherits a personal Philosophy World) | Interesting. A model where a World `extends` a parent Philosophy bundle |
| Q5 | **Does Theseus's own Philosophy evolve?** Should the Theseus runtime read this `world/` bundle and take it as its own Charter? | Yes. The Charter is loaded from this bundle, not hard-coded |
| Q6 | **Tracking OKF versions.** If the spec changes after 0.3 (e.g. typed links become standard), how do we migrate `theseus.relations`? | The extension keys are isolated in a namespace, so a migration script handles it |

## Harness Engine

| # | Question | Current leaning |
|---|---|---|
| H1 | **Scope of the first Api adapters.** Which wire protocols come first? | `openai-completions` (most compatible endpoints and local models) and `anthropic-messages`. Then `openai-responses`, `google-generative-ai` |
| ~~H2~~ | ~~Sandbox~~ | **Resolved**: YOLO → [Decision](decisions/2026-12-19-yolo-execution.md) |
| H3 | **Captain session lifetime.** How is context managed when a conversation session with the user runs long? | Episodic: each turn of the cultivation loop gets a fresh briefing from the Canon, and the conversation session leaves a summary entry and moves to a new branch. The Canon is the memory, so we do not rely on long context |
| H4 | **Process structure.** Run the TUI and the core in one process, or split into daemon and client? | One process at first. Events are serde, so `rpc` mode can split them at any time |
| H6 | **Host API surface.** Which namespaces and functions go in the first version? What is the output limit? | Start with `fs`, `sh`, `memo`, `report`. Truncate output at about 8k tokens and give the full text as a Ledger reference |
| R1 | **First version of the evaluation set.** What do we start with? | Tasks from the Theseus repository itself (doc validation, spec checks, small feature implementations) and past runs the user has confirmed |
| R2 | **Regression criteria.** How far must which metrics drop before a rollback? | When the lower bound of the evaluation score's confidence interval falls below the previous one, or the failure rate rises. If only cost goes up, it goes to a Petition |
| D1 | **Sleep defaults.** Are 03:00, 30 minutes idle, 20 runs, a 6-hour interval, and no budget (10% of a daily budget the user sets) right? | Run with these values for the first month, then adjust based on the morning report's effects (promoted procedures, changes on the exam set) |
| D2 | ~~**Generating fantasy tasks.**~~ | Resolved: [Fantasy tasks and lineage](architecture/fantasy-tasks.md) |
| L1 | ~~**Density of the log.**~~ | Resolved: recommendation adopted. [Logbook §7](architecture/logbook.md) |
| D3 | **Fantasy task numbers.** Are the difficulty band k, the 1/3 fantasy ratio, the 30% budget, and the transfer correlation threshold right? | Run with these values for the first month, then adjust based on the transfer metrics in the morning report |
| H5 | **Source of the model catalog.** What should the bundled catalog be generated from? | Public metadata such as models.dev, plus manual overrides |

## Formal Foundation

| # | Question | Current leaning |
|---|---|---|
| F1 | **Specification language.** Plain TLA+, or Quint (a modern syntax based on TLA) alongside it? In particular, which is better for user World specifications written by the Logician (an LLM)? | The Theseus core is written in TLA+. For user Worlds, decide after comparing the Logician's output quality directly |
| F2 | **Trace validation method.** How are Ledger events fed to TLC? | Generate event JSON as `*Trace.tla` constants and check with TLC. All test traces in CI; sampling in production |
| F3 | **When to adopt Apalache.** | When a specification (Dispatch, for example) hits state explosion that TLC struggles with |
| F4 | **Replaying concurrent host calls.** For calls sent concurrently with `Promise.all`, does a rule that journals both the sequence number (call order) and the arrival order, and replays from them, preserve determinism? | Extend `Journal.tla` to concurrent calls and verify it before implementing |
