---
type: Design
title: Genesis and the Cultivation Loop
description: The Genesis procedure that builds a World from an intent, and the 7-step cultivation loop that keeps tending it.
status: stable
tags: [loop, lifecycle, goals]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: depends_on, to: knowledge-store.md}
    - {rel: depends_on, to: crew-swarm.md}
---

# Genesis and the Cultivation Loop

## Status (build)

As of commit `2d68708` (2026-12-19), the seven-step loop is not built. There is no Captain state machine. What exists:

- A first Genesis is built (2026-12-25, `theseus-genesis`, [`spec/Genesis.tla`](../../spec/Genesis.tla)). While the project has no World (or the personal World still has its starter page), the first message in the TUI comes back with "Is this your first goal?", and a pick makes it one. With a model connected, a question is answered instead, and a goal may come out of that talk ([Conversation](conversation.md#before-there-is-a-world)). Theseus asks three fixed questions (who it is for, what gets better when it is done, what it must keep to or never do), each of which can be skipped, and lays the answers on one card. The card says of each answer whether it holds for all work here from now on or for this goal only. At first only "what gets better" holds for everything, as what the project is for; a pick on the line changes that. Until the user agrees to that card, `Esc` takes back the last answer and "Start over" (or `/new`) drops the goal; the Ledger keeps that it was dropped. Nothing is written to the World before the agreement. Then `world.md`, titled with the name of the project's folder, and `goals/first-goal.md` under it are written through the Canon, and `philosophy/what-to-keep-to.md` if what to keep to holds for everything. What holds for the goal only stands on the goal's page, and only crews whose work serves that goal are told it. One agreement is one commit, which carries the user's verification too: a crash leaves either all of the pages or none. Where a git hook or a filter may change a page on its way, the verification does not go in with it: each page gets it in a commit of its own, once it reads as the card said. If something changes a page all the same, a second commit takes the verification of that page back. Then the first Task sails. Without a "why" that holds for everything the World stays a draft. A World made before 2026-12-25's change keeps its title, its pages and its `philosophy/what-wins.md`. A `world.md` edited by hand meanwhile stands, and Genesis steps back. The World follows the git branch and the Ledger does not: on a branch without the World, Theseus names a branch that has it and asks nothing again ([decision](../decisions/2026-12-25-world-per-project.md)).
- It differs from the table below: steps 1, 3, 5 and 6 are folded into one short talk. Step 2 (worldview), step 4 (Minotaur), the counterarguments, and questions fitted to the goal by a model are not built.

- Step 4 Dispatch is `theseus dispatch` and `/dispatch` in the TUI. The user starts it. Its autonomy levels match this page. L0 asks before every dispatch. L1 dispatches Tasks inside a Voyage and asks for the rest. L2 dispatches a Task outside any Voyage and proposes a Voyage for it. The level is the `--autonomy` option, or on the bridge the mode in force ([Conversation](conversation.md)), which may change while crews are at sea.
- Steps 5 and 6 have no Captain. The sovereign decides each Proposal on the bridge or with `theseus approve` and `theseus reject`, and an approved one is inscribed at once ([how](knowledge-store.md)).
- The night is in tested libraries (`theseus-dream`, `theseus-night`) that no command runs yet.

## Genesis — creating the world (once)

Builds the World bundle from the user's first intent. Each step is a **conversation**, and the result is written to the Canon at the end of each step.

| # | Step | What Theseus asks | Output |
|---|---|---|---|
| 1 | **Intent** | What do you want to achieve? Why now? | Draft `world.md` |
| 2 | **Worldview** | Who and what exists in this world? What forces (constraints, competition, time) act on it? | Drafts of `ontology/kinds/*`, `atlas/*` |
| 3 | **Philosophy** | What do you value? When two values conflict, which wins? What will you not do? | `Principle`, `Non-Goal`, `charter.md` |
| 4 | **Minotaur** | What is the biggest thing that could make this fail? | `risks/*` |
| 5 | **Vision & Thread** | What does the world look like when it succeeds? What are the first Epoch and the first Voyage? | Vision fixed, `thread/*` |
| 6 | **Ratify** | The user verifies the Philosophy and the Vision | `verified: human:*` → `stable` |

At every step Theseus presents at least one **counterargument (steelman)**. Surfacing tensions the user has not yet seen
is Theseus's core contribution to deepening the worldview.

## Cultivation loop — ongoing operation

```
   ┌──▶ 1 Sense ──▶ 2 Orient ──▶ 3 Chart ──▶ 4 Dispatch ──┐
   │                                                     ▼
   └─── 7 Report ◀── 6 Inscribe ◀── 5 Review ◀── (Crew runs)
```

| # | Step | What it does | Mainly reads / writes |
|---|---|---|---|
| 1 | **Sense** | Collect new events: user input, Crew completion, direct Canon edits, `stale_after` expiry, external signals | Ledger events |
| 2 | **Orient** | Regenerate the Index, check invariants, detect broken Threads, `contradicts`, and stale knowledge | Index violations |
| 3 | **Chart** | Create and revise goals: assess progress → propose, complete, or retire Voyages; break down and prioritize Tasks | Canon thread (proposed), Ledger tasks |
| 4 | **Dispatch** | Assign Tasks to Crews based on budget and dependencies, run in parallel | Ledger runs |
| 5 | **Review** | Verify Crew output. Another Crew (the Auditor) cross-reviews | Ledger proposals |
| 6 | **Inscribe** | Apply approved Proposals to the Canon, with `log.md` and a git commit | Canon |
| 7 | **Report** | Report to the user. Anything that needs a decision is raised as a **Petition** | TUI |

### Driving the loop

- **Event-driven**: when a new event arrives at Sense, the loop runs one cycle.
- **Heartbeat**: even without events, Orient and Chart run periodically to find stalled goals.
- **Autonomy level** (user setting):
  - `L0 Advisor`: goes only as far as Chart and gets approval for every Dispatch.
  - `L1 Pilot`: handles Tasks inside a Voyage autonomously and gets approval for new Voyages.
  - `L2 Captain`: autonomous up to creating Voyages, and gets approval for Epochs, the Philosophy, and the Vision.
  - The Philosophy and the Vision need approval at every level ([Charter Article 1](../philosophy/charter.md)).
- **Night (Dreaming)**: if the cultivation loop is the rhythm of the day, [Dreaming](dreaming.md) is the rhythm of the night. At a set time or when idle, Theseus goes to sleep, moves the day's experience into the Canon, rehearses self-improvement proposals, and prepares the next voyage. Planks are changed only when no one is sailing.

### How goals keep emerging

- When a Voyage ends, a **Retrospective** is written, and from it 2–3 candidates for the next Voyage are proposed.
- When an Observation affects an Epoch's measures, an Epoch revision is proposed.
- When a Risk's likelihood or impact grows, a Voyage that `mitigates` it is proposed.
- When most of an Epoch is blocked or has become meaningless, a review of the Vision is raised as a Petition.
