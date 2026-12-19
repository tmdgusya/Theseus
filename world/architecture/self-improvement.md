---
type: Design
title: Self-Improvement
description: How Theseus replaces its own rigging and hull. Observe → propose → gate → apply → monitor → roll back. It cannot change its keel on its own.
status: draft
tags: [rsi, self-improvement, eval, procedures]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T17:00:00Z"}
theseus:
  relations:
    - {rel: derived_from, to: ../decisions/2026-12-19-self-improvement.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: depends_on, to: harness-engine.md}
    - {rel: depends_on, to: cultivation-loop.md}
---

# Self-Improvement

Theseus tends itself the way it tends the user's World. It treats itself as **a World called Theseus**.
The same Canon governance, the same Ledger, and the same spec discipline apply. The only difference is the layers that decide what it may change on its own.

## 1. Layers

```
        ┌─────────────────────────────────── Rigging ───────────────────────────────────┐   gate passed → applied automatically
        │ role prompts · host API descriptions · procedures                             │
        ├──────────────────────────────────── Hull ─────────────────────────────────────┤   sovereign (default): gate + Petition
        │ engine code · policies · new host functions                                   │   YOLO (optional): gate passed → applied automatically
        ├──────────────────────────────────── Keel ─────────────────────────────────────┤   always the sovereign only
        │ Charter · TLA+ specs · evaluation criteria · journal semantics · mode setting │
        └───────────────────────────────────────────────────────────────────────────────┘
```

The user chooses the hull mode. Change it with the setting `self_improve.hull = "sovereign" | "auto"` or with `/improve hull auto` in the TUI,
and starting in `auto` from day one is fine. The mode setting itself is keel, so Theseus can only **propose** a switch through a Petition.

## 2. The cycle

Observation happens while sailing; everything from proposal to apply happens in [Dreaming](dreaming.md). It does not improve after every task.

```
observe ─▶ propose ─▶ gate ─▶ (approve) ─▶ apply ─▶ monitor ─▶ roll back on regression
 L0        Improvement   eval·tests·TLC·Auditor    new plank   compare metrics   a new change that puts back the previous plank
```

1. **Observe**: find patterns in the Ledger's execution records, journal, Retrospectives, failed `report`s, and Petition rejection reasons. This attaches after the Review stage of the cultivation loop.
2. **Propose**: an improvement enters the Canon as an `Improvement` concept. It has a layer, evidence (which executions it came from), and an expected effect.
3. **Gate**:

   | Gate | Rigging | Hull | Keel |
   |---|---|---|---|
   | Eval set | ✓ | ✓ | ✓ |
   | Tests | — | ✓ | ✓ |
   | `spec/check.sh` (TLC) | — | ✓ | ✓ |
   | Independent Auditor review (different model) | ✓ | ✓ | ✓ |
   | Sovereign approval | — | In sovereign mode | ✓ |

4. **Apply**: put in the new plank and keep the previous one.
   - For rigging, a Canon document changes.
   - For hull, the Shipwright creates a branch in the Theseus repository and, once it passes the gate, builds a new binary.
   - Earlier binaries and journals stay compatible. Journal semantics are keel, so hull changes do not alter them.
5. **Monitor**: compare metrics before and after applying (eval score, failure rate, cost, Petition rejection rate).
6. **Roll back**: when metrics drop, rigging and hull put back the previous plank on their own. A keel regression goes to the sovereign as a Petition.

## 3. The procedure library: self-improvement in code mode

The cheapest and most effective self-improvement is **procedures** in the rigging layer.

- When scripts with the same shape end in `report({status: "done"})` several times, the Cartographer proposes promoting them to a `Procedure`.
- A procedure has a name, a type signature, an effect grade (the strongest grade among the host calls it contains), and source executions.
- Once it passes the gate (same result as the original script on the eval set, Auditor review), it appears in the host API declaration as `procedures.*`. From then on the model calls it like a function.
- host calls inside a procedure still go through the journal. A procedure is not an execution path; it is just a named script.
- Procedures that go unused or regress become `deprecated`.

The more it is used, the larger the ship's vocabulary grows.

## 4. The eval set

Without an eval set, self-improvement is random change. So the eval set is a precondition for self-improvement, and it lives in the keel.

- It has three sources: tasks the user specifies, past executions whose results the user confirmed, and counterexample scenarios the Logician builds from specs.
- It is split in two. The **practice set** is visible to the dream and is used to refine improvements. The **exam set** is hidden from the dream (blocked by a host grant) and is used only at the gate. Fantasy tasks the dream makes are used only for practice and never for verdicts. This keeps it from grading itself on problems it wrote ([Fantasy Tasks & Lineage](fantasy-tasks.md)).
- Grading prefers mechanical methods such as tests, TLC, and link checks. When model grading is needed, a model from a different provider does it.
- Evals run on real models, not a mock provider. The cost is budgeted separately (Article 6).
- Theseus may propose adding to the eval set. Only the sovereign changes or removes items.

## 5. What the spec guarantees

[`spec/SelfImprove.tla`](../../spec/SelfImprove.tla) explores all of the following.
- Change proposals across the three layers
- Gate success and failure
- Sovereign approval and rejection
- Regressions after apply
- Mode switches the user makes at any time

The properties below were checked across this whole space. They passed over 104,120 states, and five variants with deliberately injected bugs were each caught by the matching property.

| Property | Meaning |
|---|---|
| `KeelOnlyBySovereign` | The keel does not change without the sovereign's approval |
| `HullSovereignWhileGuarded` | Every hull change applied while in sovereign mode was approved |
| `GatesBeforeApply` | A change that has not passed the gate is not applied |
| `ModeOnlyByHuman` | A step that changes the hull mode is always the sovereign's step |
| `ChangesAppendOnly` | Change records are never erased, and finished changes do not come back to life |
| `RegressionHealed` | Rigging and hull regressions are eventually rolled back |

## 6. Implementation order

The engine comes first. Self-improvement goes in layer by layer once there is something to fix.

1. Observe: execution metrics and Retrospectives (together with the engine)
2. The first version of the eval set (keel)
3. Rigging: procedure library, prompt improvements
4. Hull: sovereign mode first. YOLO is turned on with one setting when the user wants it
