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
- Dispatcher: it takes proposed Tasks once their dependencies have finished, decides each under the autonomy level (L0, L1 or L2), and sails at most `--max` crews at once (default 4). It decides a Task only when a crew can take it at once, so nothing is queued: a changed mode, a stop or a crash finds the others undecided. A run that ends in a provider error or refusal is retried on the role's next model as a new run. An Auditor runs on a different provider from the work it reviews. [`Dispatch.tla`](../../spec/Dispatch.tla) specifies this protocol, and `spec/dispatch-trace-check.sh` replays real dispatches against it.
- Parts: what a crew splits its work into starts as far as [the sovereign picked it](conversation.md#parts-of-started-work). A dispatcher sent only by picks (`Sender::Picks`) decides those and leaves the rest alone. One dispatcher runs in a process: whoever asks for more while it is out wakes it (`Errand`), and it does not wait for the crews at sea first.
- Harbor: a `Setup` may hold a `Harbor`, the dream keeper of [Dreaming](dreaming.md). Every crew asks it before it sails. The first crew out is `Dreaming.tla`'s `CrewStart`, and the last one back is `CrewEnd`. It is refused only while nobody is aboard and enough experience waits for a sleep. The bridge sends out what was refused then as soon as crews may leave again, and yolo starts no offer meanwhile. A refused crew stays in port and its Task undecided: the dispatch report prints `<task> stays in port: <why>`, and the next dispatch decides it. `theseus tui` and `theseus watch` set a harbor when they keep the ship. `theseus run`, `theseus dispatch`, and a second TUI on the same ledger set none, so their crews do not ask.
- Voyages: when `settle` finishes the last unfinished Task of a Voyage, it emits `CrewEvent::VoyageClosed`, and the harbor tells the keeper.
- Settling: a Task whose last run is a dream earns no status from it. Dispatch never settles the standing Task "Tend Theseus".
- Stopping: the sovereign stops one Task, from the bridge ("Stop it", `/stop task/N`, or `→` then `Enter` in Work) or with `theseus stop task/N`. The stop is a row in the Ledger (`stops`), written before anything acts on it, so no crash loses it and it reaches a crew in another process: a crew looks for it five times a second. The store refuses every later run of that Task. What the Task was split into goes with it. The crew comes back, an effect it had begun is recorded as cut short, the run ends as aborted and the Task as failed, and a Task that waited for it is held.
- Stopping everything: `/stop all` is one sentence, "nothing goes on until I say so" (`StopAll` in [`Dispatch.tla`](../../spec/Dispatch.tla)). It stops all work under way, in any window or in none: with a crew at it, or waiting for a crew, for a model or for an answer. What had not started loses what it would have been sent for, and waits: a `/dispatch`, a pick, a card's promise and yolo from before it send nobody any more, also after a restart or in another mode. The answer names both. A row in `all_stops` and the stops are one commit. A question whether something may start stays, for a yes to it is a new word. `theseus watch` sends nothing more until it is started again.
- What a dispatch was for: each decision in `dispatches` names the pick or the standing order that sent it, and `word` says that the user had asked for whatever is ready. A process that goes on with cut-off work, or an answer about one Task, sends other work only where that word is there and holds. That a crew was out proves none.
- One crew per Task: a process that works on a Task holds a lock file for it beside the Ledger (`<ledger>.crews/<task>`), which names that process. The operating system frees it however the process ends. So two processes on one Ledger never work the same Task, and the bridge shows work as under way only while somebody holds it.
- Going on: opening the bridge goes on with the work that a process which is gone left in the middle, in every autonomy mode, and says which. So does `theseus resume`. Both take up the same work, in the folder it began in, also a Task that was dispatched just before its process died; neither takes up what was stopped, or what another process holds. A `/dispatch` goes on as one: it also sends what waited for the work that was cut off. A crew that was out for a pick, an answer or yolo goes on alone. Work whose models cannot be called stays as it is until one is connected, and work that could not go on waits for Continue or `/resume`. If its folder is gone the work is not run, and the message names it.
- Commands: `sh` runs in a process group of its own, which ends when the run is stopped, when Theseus quits, and when Theseus is killed. What a command leaves in the background is in that group too. While it holds the command's output open, the command has not ended, and the time limit and a stop still reach it. Otherwise it may go on while its run does, and ends when the run ends, waits for an answer, or is stopped. A process that leaves the group (`setsid`) is not ended, unless [the shield](../decisions/2026-12-26-shield-for-crews.md) is up: then a run's commands share a space of processes that ends with the run, and all in it. The shield is off until the user turns it on.
- Built differently: the concurrency limit is the `--max` option, not a Ledger budget. Budgets cap spend per day, per Task and per run (`[budget]` in the configuration). There is no Voyage budget. A crew's briefing holds its Task, [what was agreed about it](conversation.md#what-was-agreed), what was [passed on](conversation.md#passed-on-from-the-talk) to its crews since, that it can read [the talk it came from](conversation.md#the-talk-behind-the-work), [the rules the user keeps](conversation.md#what-holds-from-now-on), what the user decided about the project, the Goal it serves, the Thread up to the Vision, its parent, and its dependencies with their reports. Index search is not in it.
- The Shipwright may ask the user (`petition.ask`). It meets choices that only the user can make, such as the number of columns in a table. Its instructions tell it to look first and to ask only what it cannot find out.
- Not built: a failed Task does not record an Observation, the Navigator does not replan, and a repeated failure does not raise a Petition. No Captain reviews Proposals: the sovereign approves or rejects each one, and an approved one is inscribed ([how](knowledge-store.md)).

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
- Work offered in a conversation goes to the role Theseus names, picked by what the role may do, else to the Shipwright. A word in its title sends it nowhere: "the report" is not work for the Herald. Work without a role from anywhere else is still routed by the words of its title.
- A failed Task records its cause as an Observation, and the Navigator replans. If the same failure repeats, it is raised as a Petition.
- Crew runs execute on the provider-agnostic [Harness Engine](harness-engine.md). A role names its model only by model alias.
