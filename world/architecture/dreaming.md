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

## Status (build)

As of commit `83f8488` (2026-12-19), the night runs in the product. `theseus tui` and `theseus watch` keep the ship and dream when Theseus sleeps. `theseus dream now|off|on|status` gives orders from a shell.

- Built: the scheduler is `Dreaming.tla` transcribed with the same names. A BFS of the Rust transition system reaches exactly TLC's 1,226 states. `DreamConfig` holds the `dreaming.*` settings of §2. A dream is one Run of origin `dream`, with one execution per phase, journaled by key, so a resumed dream writes nothing twice. It yields when the user or a crew comes aboard and resumes at the same phase. Replay reads only waking executions and proposes draft Observations and Risks with provenance. Abstract finds repeated script shapes with oxc ASTs and stages procedure candidates. Rehearse (in `theseus-night`) practices procedure candidates, and a rigging or hull change the Shipwright writes for each failure, on the night's real failures and on fantasies anchored to them. Anticipate prepares briefings for ready Tasks that go live only after Apply. Report always runs, even when the budget cuts the rest.
- Who keeps the ship: one process per ledger runs the dream keeper. It holds a lock on `<db>.keeper`, a file beside the ledger that names the holder. `theseus tui` keeps the ship while it is open. `theseus watch` keeps it headless and runs a dispatch round every `--every` seconds (default 600). When neither runs, `theseus dream now|off|on` keeps it for that one order, and `now` sleeps to the morning report and then applies what the dream prepared. A process that does not keep the ship writes its order to the `dream_orders` table of the Ledger file. The keeper takes each order once and records what came of it. `theseus dream status` prints the keeper, the scheduler, what the day's dreams may still spend, and the last dream.
- The dream's model: `dreaming.model` names it, as `theseus run --model` does. Without it, the dream uses the first model of the `shipwright` crew role that resolves. The keeper names what it goes without (a model, an exam set, a hull line, an auditor) in a note at start.
- Budget: dreams have none unless the user sets one. Then the dreams of one UTC day share `dreaming.budget_share` (default 10%) of it. It is `[budget] daily.tokens`, or `dreaming.daily_budget` when `[budget]` caps no daily tokens. A daily money cap is shared the same way, and alone it brings no cap in tokens. `dreaming.budget_share` set alone is a share of 2,000,000 tokens, as it was when it was written. A dream that gave way goes on under the limit there is when it goes on. Every model request of a dream, the auditor's review included, is a spend row metered as `Spender::Call` of its execution, so one daily budget binds dreams and crews. Where there is a limit, a request goes out only if its largest possible cost fits both the phase's budget and what the day's dreams have left. When the dreams' share or the day's budget runs out during a dream, the dream goes to its report, and the record lists each skipped phase as a cut with the reason `Budget`. `theseus budget` prints the dreams' spend, against their share if they have one.
- What ends a sleep without a budget: every phase runs once and asks a bounded number of times. Replay reads each execution once, with one request for each kind of failure that may be proposed (§3 ①). Rehearse asks for one change against each failure, tries each fantasy as often as its difficulty band says, and has each improvement reviewed once. An answer is at most 1,024 tokens (`max_output`), and nothing is asked twice in one sleep. Evidence longer than the model's context window is read from both ends.
- The crew gate: crews ask the keeper before they sail ([Crew Swarm](crew-swarm.md)). The first crew out is `Dreaming.tla`'s `CrewStart`, and the last one back is `CrewEnd`. While `dreaming.executions` waking executions wait to be digested and nobody is aboard, `CrewStart` is refused and the crew stays in port until Theseus sleeps or `/dream off`. While the sovereign is aboard it is never refused: work they start does not wait for a sleep. A closed Voyage counts as enough experience.
- Presence: the TUI tells the keeper that the sovereign is aboard when they use the Console, answer a Petition, or ask for a correction. After 5 minutes with none of these, the TUI tells the keeper that the sovereign left, and `dreaming.idle` counts from there. `/dream now` also counts as leaving. `theseus watch` reports nobody aboard.
- Built differently: the dream is a Run under the standing Task "Tend Theseus", not a Voyage "Tending Theseus" (§5). The morning report is a Dream record in the Ledger file's `dream_records` table plus night-watch logbook entries, not a `Dream` concept in the Canon. Anticipate does not rebuild the Index, because there is no Index. `dreaming.budget_share` caps the day's dreams together, not one sleep (§2): where there is a limit, a sleep may spend what the day's dreams have left.
- Not built: presence from key presses (moving between views does not count as being aboard), a practice set, and a Pareto front of candidates. Crews that `theseus run` or `theseus dispatch` start do not ask the keeper. Neither do crews from a second TUI while another process keeps the ship.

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
| Budget for one sleep | None. 10% of the daily budget if the user sets one |

- **When the user or a Crew moves, the dream yields at once.** A dream is also a Run on the engine, so its progress stays in the journal and continues in the next sleep through [journal replay](harness-engine.md).
- **Sleep can be postponed, but not forever.** When experience has built up to the limit and the user is away, the Dispatcher lets Theseus sleep before it launches the next autonomous Crew.
  This keeps Crews running nonstop from leaving Theseus never able to sleep.
- The user can put it to sleep right away with `/dream now` and turn it off with `/dream off`.

## 3. The five stages of a dream

```
falls asleep ─▶ ① Replay ─▶ ② Abstract ─▶ ③ Rehearse ─▶ ④ Anticipate ─▶ ⑤ Report ─▶ wakes ─▶ (when no one is around) plank swap
          if there is a budget and it runs out, skip the remaining stages and go straight to ⑤
```

### ① Replay — episodes into knowledge

- **Input**: the Ledger since the last sleep (executions, journal, failed `report`s, Petitions and their answers). **Read only.**
- **Output**: incremental Proposals against the Canon.
  - New Observations and Risks. An error of a tool or a script is one only as a lesson: its kind came back in at least 3 different Tasks, counted over every night, and the model finds something to do differently next time. Until then it stays in the Ledger. All such lessons of one night are one Proposal, and a kind that was proposed before is not proposed again. A kind the sovereign rejected brings no improvement candidate to Rehearse either.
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

It **always runs**, even when a budget ran out (Article 5). The Herald writes it. This is one under a daily budget:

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

[`spec/DreamingUncapped.tla`](../../spec/DreamingUncapped.tla) explores the same without a budget, which is how it is unless the user sets one.

The properties below were checked across both spaces (1,226 states each). Eleven variants with deliberately injected bugs were each caught by the matching property.

| Property | Meaning |
|---|---|
| `SailingMeansAwake` | When the user or a Crew is active, Theseus is awake |
| `NoSwapWhileSailing` | Planks are not swapped while sailing |
| `DreamWithinBudget` | One sleep does not exceed its budget, if it has one |
| `EachPhaseOnce` | Each stage runs at most once in a sleep |
| `OnlyABudgetCuts` | Without a budget, no stage is left out |
| `SleepEnds` | A sleep ends by itself, with a budget or without |
| `WakeOnlyAfterReport` | When it wakes on its own, it always goes through the report |
| `UserNeverWaits` | While the user is aboard, a Crew can set sail however much experience has piled up |
| `SleepBeforeAutonomy` | With nobody aboard, no Crew sets sail past a full pile of experience |
| `PressureIsDigested` | Accumulated experience is eventually digested |
| `StagedIsApplied` | Staged changes eventually reach the apply stage (SelfImprove decides whether to apply them) |
