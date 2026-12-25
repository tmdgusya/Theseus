---
type: Decision
title: Knowledge Store — Canon / Ledger / Index
description: The canonical record is OKF+git, operational state is a SQLite Ledger, and graph, search, and embeddings are an Index that can be rebuilt from the Canon.
status: stable
tags: [storage, database, graph]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  rationale: Separate the human-readable canonical record, the fast-changing operational state, and the disposable derived data, and give each to the engine that fits it.
  alternatives:
    - Use a graph DB (Neo4j, etc.) as the canonical record — hard for people to read and edit, and git diff and review are impossible
    - Use an RDF triple store as the canonical record — high ontological expressiveness, but heavy friction for both the user and the LLM
    - Store everything in Markdown — high-frequency state such as Tasks and execution logs pollutes the git history
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
---

# Knowledge Store

This is the Decision that implements the [Ship of Theseus](../philosophy/ship-of-theseus.md) and [Ariadne's Thread](../philosophy/ariadnes-thread.md).

## Status (build)

As of commit `2d68708` (2026-12-19):

- Canon: built in `theseus-canon`. It parses and validates the bundle, follows the Thread in memory, and implements propose, approve, inscribe and verify. Verifiers come from commit trailers, so a content change voids old verifications. Two things write to the Canon from a command: `theseus log seal`, and an approved Proposal or a `/goal`.
- Index: not built. There are no `nodes`, `edges`, FTS5 or vector tables and no `theseus reindex`.
- Ledger: built in `theseus-ledger` with different tables. The Ledger holds `tasks`, `task_deps`, `runs`, `run_calls`, `session_entries`, `executions`, `journal`, `petitions`, `proposals`, `dispatches`, `memo`, `logbook`, `spend` and `budgets`. Triggers enforce the append-only rules. There is no `events` table. Budgets cap spend per UTC day, per Task and per run, not per World or Voyage. Proposals wait in `proposals` with the text they were made against. What the sovereign decided is in `proposal_decisions`, and each step of an approved one into the Canon is in `inscriptions` (see below). The night crates keep their own tables in the same file (`dream_*`, improvements, exam runs, planks, fantasies).

```
                 ┌────────────────────────────────────────────────┐
  people, LLMs ◀▶│ CANON   OKF 0.3 Markdown bundle + git          │  slow memory · source of truth
                 │         (philosophy, ontology, goals,          │
                 │          decisions, observations)              │
                 └──────────────┬─────────────────────────────────┘
                                │ ingest (detect file changes → parse)
                 ┌──────────────▼─────────────────────────────────┐
                 │ INDEX   SQLite (derived · rebuildable anytime) │  projection for queries
                 │  nodes / edges / FTS5 / vec (embeddings)       │
                 └──────────────┬─────────────────────────────────┘
                                │ reference (concept_id)
                 ┌──────────────▼─────────────────────────────────┐
 Theseus, Crew ◀▶│ LEDGER  SQLite (operational state · backed up) │  fast memory
                 │  tasks / runs / events / proposals / budget    │
                 └────────────────────────────────────────────────┘
```

## Canon — OKF + git

- People and agents read **the same text**. LLMs handle Markdown best, and the user can edit it directly in an editor.
- A git commit = a plank replacement. `git log world/thread/` alone shows how the goals have changed over time.
- Progressive disclosure through `index.md` lets a Crew read only the parts it needs and save context.
- Only one thing can write to the Canon: the **Inscribe** step of Theseus (the Captain). Crews only submit Proposals.

## Index — SQLite (derived)

A query-only projection built by parsing the Canon. **If it is deleted, one `theseus reindex` restores it.**

| Table | Contents |
|---|---|
| `nodes` | concept_id (path), type, title, status, horizon, state, frontmatter JSON, content hash |
| `edges` | src, rel, dst, origin (`typed` = theseus.relations / `link` = body link) |
| `nodes_fts` | FTS5 full-text search |
| `nodes_vec` | Embeddings (sqlite-vec). For semantic search and for finding duplicate or contradiction candidates |
| `violations` | Charter invariant violations, Kind constraint violations, broken Threads |

Graph traversal (following the Thread, computing impact) uses **recursive CTEs**. One World holds thousands to tens of thousands of nodes, so this is enough.

### From a decision to a commit

A decision is a row in the Ledger and an inscription is a commit in git. No transaction spans both, so an inscription takes steps, as [`Canon.tla`](../../spec/Canon.tla) has them:

1. The sovereign approves with `theseus approve`, on the bridge, or by setting a goal with `/goal`. Nobody asks them before that whether a change may be put forward. The decision is recorded first, with a random mark, and is final.
2. Whoever inscribes takes the pen, a file lock in the git directory that a dead process cannot keep. It first puts back files that an earlier crash left written without their commit: only files that hold exactly what the Ledger says was about to be written, and that have no other text staged.
3. If a commit with this mark exists already, the crash came after it. It is recorded, and nothing is written again.
4. The change is checked against the Canon as it is now. If its concept no longer reads as it did when the change was made, the Proposal is refused as a conflict, for good.
5. Files with uncommitted changes are left alone, and the approval waits for another try. Otherwise the Ledger records which files will hold what, the files are written, and one commit carries them with `Proposed-by`, `Approved-by`, the mark (`Inscription`) and, by step 6, `Verified-by`. The commit runs the user's own hooks and signing. Git gets a session without a terminal, so none of them can ask there or draw over the bridge, and ten minutes. A commit that fails or runs out of time leaves the files as they were, and the approval waits for another try with the reason beside it. If a hook or a person wrote in one of them meanwhile, that text goes into git under `refs/theseus/found/`, and the reason says how to read it. The bridge does all this on a thread of its own and stays usable meanwhile.
6. If the sovereign picked it themselves and it says what they want (Philosophy, the Vision, a Goal, a [rule they keep](conversation.md#what-holds-from-now-on)), their pick verifies it too: `human:owner` is in `verified` and the page is `stable`. That is in the same commit, so one pick is one commit. In a repository where a commit hook or a filter may change the page on its way, it waits: a second commit adds the verification, only while the page reads word for word as they were shown (`VerifiedAsShown`). A page that a hook changed stays a draft. An Observation is not true because somebody wants it, so approving one does not verify it.
7. The Ledger records the commit. The decision itself is in the logbook since step 1, signed by the Captain, written in the same transaction. What became of it is one more line, signed by the operator. Both cite `proposal/N`. If a hook or a filter made the committed text differ from the approved one, the change stands and the reply, the logbook line and `theseus why` say so.

A Proposal from before the Ledger kept that text cannot be approved, only rejected, unless it creates a file.

## Ledger — SQLite (operational)

| Table | Contents |
|---|---|
| `tasks` | id, goal_id (→Canon), title, state, crew_role, priority, attempts, budget |
| `runs` | One Crew execution. Input context, output, tokens and time, result |
| `proposals` | Canon change proposals (diffs) submitted by Crews. They wait until the sovereign decides |
| `events` | Append-only log of every state transition. The source of the TUI timeline |
| `budget` | Time, token, and cost limits and usage per World and per Voyage |

The Ledger is not derived data, so it is backed up. But when a Task finishes and leaves **a result that matters to the world**,
that result must be promoted to the Canon (Observation, Decision, Artifact). No truth should live only in the Ledger.

## Why not a graph DB

- A graph is a **data model**. It does not need a separate engine. The Canon itself is a graph (file = node, relation = edge).
- For a single-user local TUI agent, a server DB is an operational burden, and the embedded graph DB ecosystem is still in flux.
- If one SQLite handles both the Index and the Ledger, deployment is one binary and one `.theseus/` directory.
- **Extension point**: if formal reasoning (OWL) or SHACL validation becomes necessary, attach a Canon → RDF projector and load it into an embedded triple store.
  Like the Index, it is derived data, so the canonical structure does not change. ([open question Q3](../open-questions.md))
