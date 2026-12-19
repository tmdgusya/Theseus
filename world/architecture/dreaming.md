---
type: Design
title: Dreaming
description: The night of Theseus. During sleep it moves the experience that piled up in the Ledger while awake into knowledge and procedures in the Canon, rehearses improvements, and prepares the next voyage. Planks are swapped only when no one is sailing.
status: draft
tags: [dreaming, consolidation, self-improvement, sleep-time]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T18:00:00Z"}
sources:
  - https://arxiv.org/abs/2006.08381
  - https://arxiv.org/abs/2504.13171
  - https://arxiv.org/abs/2510.04618
  - https://arxiv.org/abs/2605.20616
  - https://arxiv.org/abs/2606.03979
  - https://arxiv.org/abs/2507.19457
  - https://arxiv.org/abs/2505.22954
  - https://claude.com/blog/new-in-claude-managed-agents
theseus:
  relations:
    - {rel: derived_from, to: ../decisions/2026-12-19-dreaming.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: part_of, to: self-improvement.md}
    - {rel: depends_on, to: harness-engine.md}
    - {rel: depends_on, to: knowledge-store.md}
---

# Dreaming

By day the ship sails. By night it is repaired.

## 0. Core metaphor: hippocampus and neocortex

In the **complementary learning systems** theory from neuroscience, the brain uses two stores.
- The hippocampus records episodes quickly.
- The neocortex builds up knowledge slowly.
- Sleep is when the brain replays hippocampal episodes and moves them into the neocortex.

Theseus has this structure from the start.

| Brain | Theseus | Character |
|---|---|---|
| Hippocampus | **Ledger** (executions, journal, events) | Fast, episodic, operational state |
| Neocortex | **Canon** (OKF concepts, procedures, Philosophy) | Slow, semantic, verified knowledge |
| Sleep | **Dreaming** | Moves experience from the Ledger into knowledge in the Canon |

## 1. What we learned from research and what Philosophy filtered out

| Research | What we learned | In Theseus | Philosophy's judgment |
|---|---|---|---|
| [DreamCoder](https://arxiv.org/abs/2006.08381) (PLDI 2021) | Solve problems while awake; during sleep, **abstract** the common parts of the solutions **into a library**, and practice on **fantasy tasks** drawn from the library | The Abstract stage (procedure promotion), fantasy tasks in the Rehearse stage | Fits as is because of code mode. A solution is a script |
| [Sleep-time Compute](https://arxiv.org/abs/2504.13171) (Letta, 2025) | Thinking about the context before a question arrives cuts compute at question time. The effect grows the **more predictable** the question is | The Anticipate stage: prepare briefings for the next Task in advance | Ariadne's Thread makes the next question easy to predict. The next Task is already in the Thread |
| [ACE](https://arxiv.org/abs/2510.04618) (ICLR 2026) | When an LLM **rewrites** accumulated context **wholesale, it collapses** (a short summary with the details gone). Context has to grow and be refined by incremental deltas. But ACE only appends; it cannot prune | Every output of Replay is an **incremental Proposal**. Full rewrites are forbidden | Same as the plank principle. We already have pruning: `deprecated` + `superseded_by` |
| [Auto-Dreamer](https://arxiv.org/abs/2605.20616) (2026) | Treats one region of memory as **read-only evidence**, checks the trajectories linked by provenance, then writes a compressed version that replaces that region | Replay only reads the Ledger; its results carry provenance (execution, seq) and replace older concepts via `superseded_by` | Keeps both the Thread and the plank |
| [Language Models Need Sleep](https://arxiv.org/abs/2606.03979) (2026) | Doing **consolidation first** and then dreaming reduces forgetting. But it edits weights | Stage order: Replay → Abstract → Rehearse | **We do not touch weights.** The model is a plank. Knowledge inside a model is lost when the model is swapped. Knowledge lives in the Canon |
| [GEPA](https://arxiv.org/abs/2507.19457) (ICLR 2026) | Reflects on trajectories in natural language to fix prompts, and keeps a **Pareto front** to avoid local optima | Rigging improvements in the Rehearse stage (role prompts, host API descriptions) | Candidates are archived, not deleted (plank) |
| [Darwin Gödel Machine](https://arxiv.org/abs/2505.22954) (ICLR 2026) | Keeps every variant that edited its own code in an **archive** and validates them empirically. **Objective hacking**, gaming the evaluation metric, was observed | A candidate archive for hull improvements. The exam set is hidden from the dream | The evaluation criteria are keel (Article 8). An Auditor on a different model reviews |
| [Dreaming in Claude Managed Agents](https://claude.com/blog/new-in-claude-managed-agents) (2026) | A scheduled process reviews past sessions and consolidates memory. You choose automatic apply or apply after review | Rigging is automatic; hull is sovereign (default) or YOLO | Same as the layers in [Self-Improvement](self-improvement.md) |

## 2. When it sleeps

Conditions are combined. When no one is sailing and enough time has passed since the last sleep, Theseus sleeps if any of the following holds.

| Condition | Default (setting `dreaming.*`) |
|---|---|
| The **scheduled time** has come and there is at least one experience to digest | Daily at 03:00 (user's local time) |
| It has been **idle long enough** and **enough experience** has built up | Idle for 30 minutes or more, and 20 or more finished executions or at least one Voyage closed |

| Limit | Default |
|---|---|
| Minimum gap between two sleeps | 6 hours |
| Budget for one sleep | 10% of the daily budget |

- **When the user or a Crew moves, the dream yields at once.** A dream is also a Run on the engine, so its progress stays in the journal and continues in the next sleep through [journal replay](harness-engine.md).
- **Sleep can be postponed, but not forever.** When experience has built up to the limit and the user is away, the Dispatcher lets Theseus sleep before it launches the next autonomous Crew.
  This keeps Crews running nonstop from leaving Theseus never able to sleep.
- The user can put it to sleep right away with `/dream now` and turn it off with `/dream off`.

## 3. The five stages of a dream

```
falls asleep ─▶ ① Replay ─▶ ② Abstract ─▶ ③ Rehearse ─▶ ④ Anticipate ─▶ ⑤ Report ─▶ wakes ─▶ (when no one is around) plank swap
          when the budget runs out, skip the remaining stages and go straight to ⑤
```

### ① Replay — episodes into knowledge

- **Input**: the Ledger since the last sleep (executions, journal, failed `report`s, Petitions and their answers). **Read only.**
- **Output**: incremental Proposals against the Canon.
  - New Observations and Risks
  - Retrospective updates
  - Marking knowledge whose `stale_after` has passed
  - `contradicts` relations between concepts that contradict each other
- **Rules**:
  - Every output carries provenance (execution, seq).
  - Concepts are not rewritten wholesale (prevents ACE-style collapse).
  - Old concepts are not deleted; they are replaced via `superseded_by`.
  - A proposal that touches Philosophy or Vision becomes a Petition (Article 1).
- Role in charge: Cartographer

### ② Abstract — forming habits

- Finds scripts that repeatedly ended in `done` with the same shape. Uses the oxc AST to measure structural similarity.
- Turns the common part into a **procedure candidate** with a name and a type signature (DreamCoder's library learning).
- The common part of repeated failures becomes a Risk or Open Question candidate.
- Roles in charge: Cartographer, Shipwright

### ③ Rehearse — testing improvements

- **Candidates**: procedure candidates, rigging improvements (role prompts, host API descriptions), hull patches.
- **Practice material**:
  - The **practice set** (visible to the dream)
  - Real failure cases surfaced by Replay
  - **Fantasy tasks** anchored to real executions (DreamCoder's dreaming). Detailed rules are in [Fantasy Tasks & Lineage](fantasy-tasks.md)
- **Method**:
  - Revise candidates through reflection (GEPA).
  - Keep the best candidates per task as a Pareto front.
  - Losing candidates are not deleted; they stay in the archive (DGM, plank).
- **Gate**:
  - The final verdict comes from the **exam set**.
  - The exam set is not bound to the role that dreams. A host grant blocks it, so the dream cannot see the exam questions.
  - The verdict is given by the gate harness and an Auditor on a different model.
- Roles in charge: Shipwright, Auditor, Logician (TLC for hull candidates)

### ④ Anticipate — preparing the next voyage

- Picks the Tasks that set sail next from the Thread and **prepares briefings in advance** (relevant Principles, the `serves` path, related concepts, past failures).
- Rebuilds the Index and precomputes paths up to the Vision.
- As Sleep-time Compute showed, the effect grows the more predictable the next question is. In Theseus the Thread supplies that prediction.
- Role in charge: Navigator

### ⑤ Report — the morning report

It **always runs**, even when the budget is cut off (Article 5). The Herald writes it.

```
Last night's dream (03:00–03:42, 6.1% of budget used)
  Digested          34 executions · 1 Voyage
  New knowledge     5 Observations · 1 Risk · 2 concepts superseded
  Habits            1 procedure promoted: procedures.triageIssues  (exam set +4.2%p)
  Pending apply     2 rigging (to be applied automatically) · 1 hull (⚑ needs approval)
  Anticipated       briefings ready for 3 Tasks setting sail today
  Cut off           2 Rehearse candidates deferred to the next sleep for lack of budget
```

The report stays in the Canon as a `Dream` concept and becomes the night watch of the [Logbook](logbook.md) as is. When the user returns, the TUI shows this first.

## 4. Plank swap: after waking, when no one is sailing

- The dream only **prepares** the changes to apply. It does not swap planks inside the dream.
- After waking, when neither the user nor any Crew is active, the changes are applied together.
- Which changes are automatic and which are Petitions is decided by the layers (rigging · hull · keel) in [Self-Improvement](self-improvement.md).
- After applying, metrics from real work are watched, and a regression is rolled back.
- **Planks are not swapped while sailing.** The Theseus the user sees is the same ship for the whole day.

## 5. Boundaries set by Philosophy

- **Ship**: weights are not edited. Everything learned is in the Canon and procedures, so it survives a model swap.
- **Thread**: every output of a dream traces back to the execution that produced it. Dream executions are stamped `origin = dream` and cannot become input to the next Replay. A dream does not pass itself off as experience ([Fantasy Tasks & Lineage](fantasy-tasks.md)).
  - The dream itself is also a Run under the standing Voyage "Tending Theseus". Theseus itself is a World.
  - There are no orphan dreams.
- **Blueprint**: when it sleeps and wakes is defined by [`spec/Dreaming.tla`](../../spec/Dreaming.tla), what gets applied by [`SelfImprove.tla`](../../spec/SelfImprove.tla), and yielding and resuming by [`Journal.tla`](../../spec/Journal.tla).
- **Sovereignty**: the user always comes first. The exam set and the evaluation criteria are keel.
- **Candor**: a dream always ends with a report. Work that was cut off is reported too.

## 6. What the spec guarantees

[`spec/Dreaming.tla`](../../spec/Dreaming.tla) explores all of the following.
- The user arriving and leaving
- Crews setting sail
- The clock alarm and idleness
- The budget running out mid-dream

The properties below were checked across this space (1,078 states). Six variants with deliberately injected bugs were each caught by the matching property.

| Property | Meaning |
|---|---|
| `SailingMeansAwake` | When the user or a Crew is active, Theseus is awake |
| `NoSwapWhileSailing` | Planks are not swapped while sailing |
| `DreamWithinBudget` | One sleep does not exceed its budget |
| `WakeOnlyAfterReport` | When it wakes on its own, it always goes through the report |
| `PressureIsDigested` | Accumulated experience is eventually digested |
| `StagedIsApplied` | Staged changes eventually reach the apply stage (SelfImprove decides whether to apply them) |
