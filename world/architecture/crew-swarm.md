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
