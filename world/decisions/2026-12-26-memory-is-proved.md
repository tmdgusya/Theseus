---
type: Decision
title: Memory is proved, not only model-checked
description: The safety rules of memory get a machine-checked proof with TLAPS, on top of TLC. All other protocols stay with TLC.
status: draft
tags: [formal-methods, tla, tlaps, memory]
generated: {by: "claude-code/opus-5.6", at: "2026-12-26T11:20:00Z"}
theseus:
  rationale: >
    A wrong memory tells the user that they decided something they did not. It grows without end, and TLC
    checks only small worlds. The user asked for memory to be verified by a state machine and a formal proof.
  alternatives:
    - TLC only, as for every other protocol — finds mistakes in a small world, and says nothing about a bigger one
    - Coq or Lean — the specification would have to be written a second time in another language, and the two could drift apart
    - Apalache with an inductive invariant — symbolic, but still for sets of a bounded size
    - Proofs for every protocol — a cost for each change of each specification, without a reason as strong as here
  relations:
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: derived_from, to: 2026-12-19-tla-foundation.md}
---

# Memory is proved, not only model-checked

[TLA+ formal specs are the foundation](2026-12-19-tla-foundation.md) turned theorem provers such as Coq and Lean down: stronger guarantees, but far too costly. That stays so for everything else. Memory is the exception, following [Daedalus' Blueprint](../philosophy/daedalus-blueprint.md).

## Why here

- **The harm is quiet.** A crash shows. A proposal remembered as a decision does not, and work is built on it.
- **It has no natural bound.** Other protocols deal with a few crews and Tasks. A ledger grows for years, and TLC looked at worlds of two or three records.
- **The user asked for it**, for this part.

## Why the cost is different now

TLAPS proves the TLA+ specification that TLC checks. Nothing is written twice, and there is one text to keep true. The specification was made to be easy to prove: the index is a function of the source, and decisions are never stored in it.

What it took: one proof module of about 500 lines, 533 obligations, checked in about two minutes.

## What is decided

- `spec/MemoryProof.tla` proves the safety properties, and that a broken or locked index stops no answer, of [`spec/Memory.tla`](../../spec/Memory.tla) for any size. What must happen some day is checked with TLC and is not proved.
- "Proved" is said only of what TLAPS checked. What TLC checked is "checked", with the size of its world.
- A change to `Memory.tla` has to pass `spec/check.sh` and `spec/prove.sh` before code follows.
- TLAPS is installed outside the repository by `scripts/fetch-tlaps.sh`, which pins the build by its SHA-256.
- Another protocol gets a proof only by a decision of its own.

## What it costs from now on

- Whoever changes the specification has to repair the proof too.
- The build is a pre-release for Linux x86-64 in this script. Its files are replaced under the same name, so one day the pinned sum will not match and somebody has to look.
- CI does not run the proof yet. Adding it is part of building memory.
