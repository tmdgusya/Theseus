---
type: Design
title: Top-level Architecture
description: Theseus's seven-layer structure and five design laws, derived from the three principles (the ship, the Thread, the Blueprint).
status: stable
tags: [architecture, overview]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: governed_by, to: ../philosophy/charter.md}
    - {rel: has_part, to: harness-engine.md}
    - {rel: has_part, to: knowledge-store.md}
    - {rel: has_part, to: cultivation-loop.md}
    - {rel: has_part, to: crew-swarm.md}
    - {rel: has_part, to: formal-foundation.md}
    - {rel: has_part, to: tui.md}
---

# Top-level Architecture

The visualization is in [`docs/architecture.html`](../../docs/architecture.html). No component exists that the principles cannot explain.

## Status (build)

As of commit `2d68708` (2026-12-19):

- Built: Bridge (`theseus tui`, and `--print` and `--json` on `run`, `dispatch` and `resume`), Crew (roles and the dispatcher), Harness (`theseus-ai`, `theseus-loop`, `theseus-script`, `theseus-host`), Memory (Canon and Ledger), and Blueprint (12 TLC models and four trace checks that replay real runs).
- Not built: the Captain layer. There is no cultivation-loop state machine and no `theseus-captain` crate, so Dispatch runs only when the user calls it. The Index is not built. The `rpc` mode is not built. On the Recording path, the sovereign, not a Captain, approves Proposals, and approval inscribes them.
- Built differently: the TUI does not subscribe to an event stream. It polls the Ledger over a read-only connection, so it shares no state with the engine (commit `cec4b80`). The `--events <file>` option writes every loop, engine and crew event as a JSON line, and the trace checks export traces from test scenarios.
- Not in the table: the night. Dreaming, fantasy practice and self-improvement are the crates `theseus-dream`, `theseus-fantasy`, `theseus-improve` and `theseus-night`. They are tested libraries that no command runs yet.

## Seven layers

| Layer | What | Thread (unit of tracing) | Plank (what can be replaced) | Details |
|---|---|---|---|---|
| Bridge | The user, the TUI, print·json·rpc modes | Intent | Client | [tui](tui.md) |
| Constitution | Philosophy → Charter → Policy hooks + TLA+ invariants | Vision ← Principle | Amended only by Petition | [charter](../philosophy/charter.md) |
| Captain | The 7-step cultivation loop, a deterministic Rust state machine | Epoch ▸ Voyage | Cadence, autonomy level | [cultivation-loop](cultivation-loop.md) |
| Crew | Dispatcher + roles (Navigator, Scout, Shipwright, Cartographer, Logician, Auditor, Herald) | Task | Role documents | [crew-swarm](crew-swarm.md) |
| Harness | `theseus-loop` (code mode loop) + `theseus-script`·`theseus-host` (host API that goes through the journal) + `theseus-ai` (provider-agnostic) | Run (a branch of the session tree) | Model, provider | [harness-engine](harness-engine.md) |
| Memory | Canon (OKF+git) · Index (derived) · Ledger (SQLite) | Event, log.md, git commit | `superseded_by`, never deletion | [knowledge-store](knowledge-store.md) |
| Blueprint | `spec/*.tla`, TLC, trace validation | Invariant | The spec changes first | [formal-foundation](formal-foundation.md) |

## Five laws

1. **Deterministic skeleton, probabilistic judgment.** A verified Rust state machine owns control flow. The LLM is called only at fixed judgment points (Chart, Crew run, Review).
2. **One write path.** The Canon changes only through the Captain's Inscribe. Crews have only `canon.propose`.
3. **Everything is an event.** The TUI, the Ledger, and trace validation subscribe to one event stream. Event names match the spec's action names.
4. **The model is a plank.** Upper layers call models only by alias. A provider is an adapter.
5. **The spec comes first.** Protocol changes happen only in the order `spec/*.tla` → TLC → mutation check → implementation.

## Key paths between layers

- **Approval**: user → (Petition) → Philosophy. This is the only way to change the Philosophy.
- **Enforcement**: Charter → Policy hooks → `before_effect` on every host call, `prepare_request` / `finish_turn` on every turn.
- **Execution**: Captain.Dispatch → Dispatcher → AgentSpec → `theseus-loop` → `theseus-ai` → provider. The model's actions arrive as scripts, and host calls go through the journal.
- **Recording**: Crew → Ledger (proposals) → Captain.Review → **Inscribe → Canon** (the only write path) → Index regeneration.
- **Proof**: Ledger events → trace validation → `spec/*.tla`.
