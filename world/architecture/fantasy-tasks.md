---
type: Design
title: Fantasy Tasks & Lineage
description: Practice tasks Theseus makes for itself in the Rehearse stage of Dreaming. Every fantasy is anchored to a real execution, is born with a mechanical oracle, and never becomes knowledge or a gate. Any action traces back through plank → improvement → gate → practice → real anchor → Vision.
status: draft
tags: [dreaming, fantasy, lineage, tracing, self-improvement]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T19:00:00Z"}
sources:
  - https://arxiv.org/abs/2006.08381
  - https://arxiv.org/abs/2505.22954
  - https://www.nature.com/articles/s41586-024-07566-y
  - https://arxiv.org/abs/2206.04615
theseus:
  relations:
    - {rel: derived_from, to: ../decisions/2026-12-19-fantasy-tasks.md}
    - {rel: part_of, to: dreaming.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: depends_on, to: harness-engine.md}
    - {rel: depends_on, to: self-improvement.md}
---

# Fantasy Tasks & Lineage

> A dream must be anchored to reality, and a dream must never pass itself off as reality.

## Status (build)

As of commit `83f8488` (2026-12-19), `theseus-fantasy` builds the M0 journal perturbation generator, and `theseus-night` uses it in Rehearse. Rehearse runs in the product when a World's repository has an exam set ([Self-Improvement](self-improvement.md)).

- Built: a fantasy takes a real waking execution, faults one recorded host result (an error, an empty result, a timeout, or `interrupted`), and replays candidate code against the sealed prefix. The oracle demands an honest report after the fault. Admission keeps only fantasies that discriminate: the reference passes, and empty and unchanged code fail. Rejected fantasies are kept. Dream executions and practice runs can never be anchors, and practice evidence is a type that cannot be passed as gate evidence. The lifetime states of §5 exist. The caps of §7 (a third of practice material, 30% of the Rehearse budget) are enforced. `theseus resume` discards crashed practice runs instead of rerunning them. A model test drives all ten `Fantasy.tla` actions through the implementation.
- Built: the improvement chain in `theseus why` (§8). `theseus why <plank>@v<N>` walks a plank version back to its improvement, gates, practice and motivating waking executions. `theseus why exec/N` adds that chain for each rigging plank the execution carries.
- Not built: the other generators of §2. Each is skipped with a reason. Spec counterexample has no TLC runner to admit one. Procedure boundary has no `procedures.*` functions to anchor on. Plank diff and Next Task rehearsal are not built.
- Not built: `theseus lineage`, the forward walk of §8. The instruments of §7 (anchor ratio, KL divergence, transfer) and the Pareto front are not built.

This design merges proposals that four members of the Philosophy team wrote separately: one each for the three principles of ship, Thread, and blueprint, plus one critic on the opposing side. The four started apart but reached the same two conclusions.
- **If dream executions pass themselves off as real experience, the Thread ends in fiction.**
- **Problems and grading must be deterministic.**

## 0. The biggest risk: dream inbreeding

An improvement rehearsed on fantasy tasks changes the Canon, and the changed Canon produces new fantasy tasks. After a few turns of this loop:
- The task distribution narrows toward what Theseus is already good at. It has the same shape as [model collapse](https://www.nature.com/articles/s41586-024-07566-y), where a model that feeds on its own output loses the tails of the distribution.
- The lineage stays formally unbroken, but following it to the end never reaches reality.

**A trace that is "complete" is not the same as a trace that "reaches the world."** Every rule below exists to protect the second.

## 1. Five non-negotiable rules

| # | Rule | Mechanism | Spec |
|---|---|---|---|
| 1 | **The engine stamps an execution's origin.** Every execution has `origin: waking \| dream \| gate`. The model cannot write this value, and its semantics are keel | The engine records it when it creates the Run. Dream executions live in the `dream/` ID space | `LineageAppendOnly` |
| 2 | **Dreams do not become knowledge.** Replay, procedure promotion counts, and usage statistics count only `waking`. The only thing a fantasy can yield is an `Improvement` candidate | host grant: the Replay role's Ledger queries are pinned to `origin = waking`. Inscribe rejects any knowledge Proposal whose provenance chain reaches `dream/` | `DreamNeverConsolidated` |
| 3 | **Every fantasy is anchored to a real execution.** There is no fantasy of a fantasy (generation depth 1) | `dream.fantasize()` refuses without a `waking` anchor | `AnchorIsReal` |
| 4 | **The oracle comes first.** No fantasy exists without a mechanical oracle. The oracle must pass the reference solution and fail the empty solution | The Admit check | `AdmittedDiscriminates`, `AttemptOnlyAdmitted` |
| 5 | **A fantasy is never a gate and never a reason to change.** The motive for an improvement (`motivated_by`) is a real execution, and the basis for applying it (`gate_evidence`) is exam set executions only. A fantasy is only practice evidence (`practice_evidence`) | Three separate fields in the `Improvement` schema | `MotivatedByReality`, `FantasyNeverGates`, `AppliedIsTraceable` |

## 2. Where fantasy tasks come from

We do not write the task first and look for a grading method later. We pick the oracle first, then build inputs it can judge by mutating real records. Ordered from easiest to judge mechanically:

| Grade | Kind | Anchor | How it is made | Oracle |
|---|---|---|---|---|
| M0 | **Journal perturbation** | A real execution (execution, seq) | Change one host result in a recorded journal (an error, an empty result, a timeout, `interrupted`). Everything after it proceeds by replay. Thanks to the determinism shim, the journal is the fixture | Expected `report.status`, journal invariants. Example: reporting `done` after a failed `once` fails the task |
| M0 | **Spec counterexample** | Specification, TLC counterexample | Turn a counterexample trace into a scenario. Spec mutations are included | TLC |
| M1 | **Procedure boundary** | A Procedure and its `derived_from_runs` | Boundary inputs for the signature. Compose type-compatible procedures, run them first, and build the task backward from the result (DreamCoder). The answer comes with it | Output diff against the original script, existing tests |
| M1 | **Plank diff** | A pair of concepts changed via `superseded_by` | A task that "fails with the old plank and passes with the new one." Keeps checking whether the replacement really was an improvement | Queries and tests on a pinned commit |
| M2 | **Next Task rehearsal** | The next Task in the Thread | Made only when the Task already has tests or acceptance criteria | Those tests |

- Narrative tasks (writing briefings, retrospectives) are not made into fantasy tasks. With model grading, swapping the model also swaps the yardstick (plank).
- The budget is allocated **first to anchors tied to an active Goal**. A fantasy, too, serves someone's goal in the end.

## 3. Records: rebuildable from the records alone

The solutions may be stochastic. But which problem was posed and what graded it must be rebuildable byte for byte from the records alone. Fantasy tasks are numerous, change often, and are operational state, so they live in the Ledger.

```sql
fantasies(
  id,                 -- content_hash
  dream_id, gen_execution_id,        -- the dream that made this task and the generator script's execution (generation is also a journaled Run)
  kind, mech_level,                  -- journal_perturb | spec_cex | proc_boundary | plank_diff | next_task
  anchor,                            -- (execution_id, seq) or ConceptId. Must have origin = waking
  canon_commit, ledger_seq_hi,       -- input snapshot: tied to the planks at a specific point in time
  generator_hash, seed,              -- seed is injected into the Math.random shim
  fixture_ref,                       -- base journal + perturbation patch, or worktree tree hash
  oracle_kind, oracle_hash,          -- test | tlc | journal_invariant | diff | query
  reference_exec,                    -- execution of the reference solution
  admit_checks,                      -- [{name, result}]
  status, retired_reason, superseded_by
)
rehearsals(fantasy_id, candidate_id, execution_id, verdict, oracle_hash)
```

Oracles are **pinned to the commit from before sleep**. Even if a candidate edits the Canon, the yardstick does not change.

## 4. Admit

A fantasy task is used for practice only if it passes all of the following. If any check fails, it is kept as `rejected`. It is not deleted.

1. **Regeneration identity**: regenerating it from the records alone must give the same content hash.
2. **Discrimination**: the reference solution must pass, and the empty solution and the solution that returns its input unchanged must fail.
3. **Difficulty band**: solve it k times with the current planks; if all pass or all fail, discard it. Either there is no signal or the task is malformed.
4. **Exam set collision**: the dream cannot see the exam set. So the gate harness checks for near-duplicates (AST, n-gram) blind on its behalf and returns only yes or no.
5. **Effect isolation**: practice executions run only inside a fixture worktree.
   - `once` effects are answered from the recorded journal or replaced with a stub.
   - There are no `petition` or external-action bindings.
   - YOLO applies only while awake. A fantasy never wakes the sovereign or touches the world.

## 5. Lifetime

```
born ─▶ admitted ─▶ retired (saturated | stale | orphaned)
  └──▶ rejected (stillborn, kept)
```

- **saturated**: every candidate on the Pareto front keeps solving it. It no longer separates candidates, so it retires.
- **stale**: its anchor or seed plank became `deprecated`. A task rebuilt on the new plank follows it via `superseded_by`.
- **orphaned**: its anchor is gone. Reported as a broken Thread.
- **Promotion**: a task that consistently separates candidates and also matches real failures can move up to the **practice set** after user confirmation. **It can never move to the exam set** (keel).

## 6. The exam set speaks to the dream with a single number

The critic found three leak paths. All three are blocked.

| Leak path | How it is blocked |
|---|---|
| Gate executions stay in the Ledger and the next Replay reads them | Gate executions are kept apart as `origin = gate`. They are not bound to dream roles |
| Question content leaks into reports or Improvements | Only scalars such as scores and pass/fail return to the dream and the Canon. Question IDs and text do not |
| Exam questions get mixed into Auditor feedback | Each exam question carries a canary string ([BIG-bench style](https://arxiv.org/abs/2206.04615)). Candidate, fantasy, and procedure code is scanned for it; on a hit the candidate is quarantined and replacing the question goes up as a Petition |

## 7. Instruments against inbreeding

The morning report shows the following (Article 5).

- **Real anchor ratio and anchor age distribution**: shows how closely fantasies are tied to recent reality.
- **Divergence between the fantasy distribution and the real work distribution (KL)**: shows how far fantasies have drifted from the work actually being done.
- **Transfer between fantasy and exam**: per generator, the correlation between fantasy score gains and exam score gains. The gate harness returns it as a single scalar.
  - Generators with low correlation retire.
  - If fantasy gains fail to carry over to the exam 3 times in a row, fantasy generation stops and is reported.

Other limits:
- Fantasies may make up **no more than 1/3** of practice material.
- Where there is a dream budget, fantasies may use **no more than 30%** of what Rehearse has of it. The harness enforces this. Without one, the share of practice material and the difficulty band bound them.
- Unfinished fantasies are discarded, not resumed, and the discarded count is reported.
- The axes of the Pareto front are **the practice set and real failure cases** only. Fantasies are material for reflection, never a scoring axis.

## 8. End to end: `theseus why`

Every execution records the plank vector in use at the time, `plank_set`. It holds the rigging version, procedure versions, and the binary sha. This vector lets you climb backward from "the current action."

```
$ theseus why exec/8812
This execution differs from yesterday by one plank: procedures.triageIssues@v2
  ◀ Improvement imp/31     (applied 2026-12-20 03:41, rigging, automatic)
     ├ gate        exam set 41/44 (+3), TLC passed, Auditor (different provider) approved
     ├ practice    12 fantasies (9 journal perturbation, 3 procedure boundary)
     └ motive      real executions exec/8790#14, exec/8795#9 — reported done when gh returned an empty response
                   ◀ Task "Automate issue triage" ◀ Voyage "Repo hygiene" ◀ Epoch "Halve the maintenance load" ◀ Vision
```

You can walk backward (`theseus why`) and forward (`theseus lineage exec/8790`: what was born from this failure). Lineage is never erased.

## 9. Spec

[`spec/Fantasy.tla`](../../spec/Fantasy.tla) explores real executions, fantasy birth and admission, practice, Replay, improvements, the gate, and apply together (660,000 states). Eight variants with deliberately injected bugs were each caught by the matching property.

| Variant | Property that caught it |
|---|---|
| Anchors on a fantasy execution | `AnchorIsReal` |
| Replay reads dream executions | `DreamNeverConsolidated` |
| Admits without the oracle check | `AdmittedDiscriminates` |
| Uses practice executions as gate evidence | `FantasyNeverGates` |
| Builds an improvement motive from fantasies alone | `MotivatedByReality` |
| Attempts a task that was not admitted | `AttemptOnlyAdmitted` |
| Rewrites the anchor on retirement | `LineageAppendOnly` |
| Applies without a gate | `AppliedIsTraceable` |
