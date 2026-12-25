---
type: Design
title: Crew Swarm
description: The roles, context scope, and write permissions of the sub-agents that Theseus (the Captain) commands.
status: stable
tags: [agents, swarm, orchestration]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: part_of, to: cultivation-loop.md}
---

# Crew Swarm

## Status (build)

As of commit `83f8488` (2026-12-19), `theseus-crew` and `theseus dispatch` build this page with these differences. `theseus crew` lists the roles as built.

- Roles: the seven roles below, plus a generic `crew` role for runs started without a role. Roles are Markdown documents, and a World overrides one with `crew/<role>.md`. Each role's grant shapes the `.d.ts` it sees and is checked again at call time. An ungranted call is journaled as `NotGranted`.
- Dispatcher: it takes proposed Tasks once their dependencies have finished, decides each under the autonomy level (L0, L1 or L2), and sails at most `--max` crews at once (default 4). A run that ends in a provider error or refusal is retried on the role's next model as a new run. An Auditor runs on a different provider from the work it reviews. [`Dispatch.tla`](../../spec/Dispatch.tla) specifies this protocol, and `spec/dispatch-trace-check.sh` replays real dispatches against it.
- Stopping: the sovereign stops one Task, from the bridge or with `theseus stop task/N`. The stop is a row in the Ledger. The crew looks for it five times a second, ends the command it runs with all its children, and comes back. The run ends as aborted and the Task as failed, a Task that waited for it is held, and nothing takes it up again.
- One crew per Task: a crew holds a lock file for its Task (`<ledger>.crews/<task>`), which the operating system frees however the process ends. So two processes on one Ledger never work the same Task, and work without a crew can be told from work under way.
- Commands die with Theseus: a command that `sh` runs ends with its children when the process does, also when it is killed.
- Harbor: a `Setup` may hold a `Harbor`, the dream keeper of [Dreaming](dreaming.md). Every crew asks it before it sails. The first crew out is `Dreaming.tla`'s `CrewStart`, and the last one back is `CrewEnd`. It is refused only while nobody is aboard and enough experience waits for a sleep. A refused crew stays in port: the dispatch report prints `<task> stays in port: <why>`, and the next dispatch sails it. `theseus tui` and `theseus watch` set a harbor when they keep the ship. `theseus run`, `theseus dispatch`, and a second TUI on the same ledger set none, so their crews do not ask.
- Voyages: when `settle` finishes the last unfinished Task of a Voyage, it emits `CrewEvent::VoyageClosed`, and the harbor tells the keeper.
- Settling: a Task whose last run is a dream earns no status from it. Dispatch never settles the standing Task "Tend Theseus".
- Built differently: the concurrency limit is the `--max` option, not a Ledger budget. Budgets cap spend per day, per Task and per run (`[budget]` in the configuration). There is no Voyage budget. A crew's briefing holds its Task, the Goal it serves, the Thread up to the Vision, its parent, and its dependencies with their reports. Related Principles and Index search are not in it.
- Not built: a failed Task does not record an Observation, the Navigator does not replan, and a repeated failure does not raise a Petition. Proposals stop at the Ledger, because no Captain Inscribe runs yet.

## Principles

- **There is one Captain.** Only Theseus writes to the Canon ([Charter Articles 3 and 4](../philosophy/charter.md)). Crews submit Proposals.
- **Crews are single-use.** A Crew runs once per Task and leaves its memory only in the Canon and the Ledger. It has no long-lived personality or state.
- **Context comes from the Thread.** The context given to a Crew = the Task + the goals on its `serves` path + related Principles + related concepts (Index search).
  A Crew always starts knowing **why it is doing this work**.
- **Verification is independent.** The Crew that builds and the Crew that reviews are different. Where possible, the models differ too.

## Default roles

| Role | What it does | Reads | Proposes (writes) |
|---|---|---|---|
| **Cartographer** | Ontology upkeep: Kind definitions, resolving duplicates and contradictions, tidying instances | ontology, atlas | Kinds, instances, `contradicts` resolutions |
| **Scout** | Research: exploring the web, codebases, documents | As needed | Observation (sources required) |
| **Shipwright** | Implementation: building code, documents, artifacts | Task-related scope | Artifact, work results |
| **Navigator** | Planning: goal decomposition, dependencies, priorities | thread, risks | Goal (proposed), Task breakdown |
| **Auditor** | Verification: reviewing artifacts, testing, checking for Charter violations | Review target + charter | Review verdict, Observation |
| **Logician** | Formalization: specifies protocols and state machines in TLA+, runs TLC, analyzes counterexamples | Target Decisions and Kinds + specs | Specification, counterexample → Observation and Risk |
| **Herald** | Reporting: summaries for the user, drafting Petitions | Ledger events, changes | Reports |

A World can add or override roles with `crew/*.md` (type: `Crew Role`). For example, a research World can have a `Reviewer #2`.

## Swarm execution

```
Navigator ── Task DAG ──▶ Dispatcher (budget, dependency, concurrency limits)
                               │
                ┌──────────────┼──────────────┐
                ▼              ▼              ▼
             Scout ×N     Shipwright ×M   Cartographer
                │              │              │
                └────── proposals ────────────┘
                               ▼
                            Auditor ──▶ Captain Inscribe
```

- The number of concurrent runs, retries per Task, and the Voyage budget are limited by the Ledger `budget` ([Charter Article 6](../philosophy/charter.md)).
- A failed Task records its cause as an Observation, and the Navigator replans. If the same failure repeats, it is raised as a Petition.
- Crew runs execute on the provider-agnostic [Harness Engine](harness-engine.md). A role names its model only by model alias.
