---
type: Principle
title: Daedalus' Blueprint — the specification comes first
description: The designer drew the labyrinth first. Theseus's core protocols exist first as formal specifications (TLA+), and it promises only properties a machine has checked.
status: stable
tags: [formal-methods, tla, verification]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  priority: foundation
  relations:
    - {rel: grounds, to: charter.md}
    - {rel: derived_from, to: ship-of-theseus.md}
    - {rel: derived_from, to: ariadnes-thread.md}
---

# Daedalus' Blueprint

Daedalus built King Minos's labyrinth. Ariadne could hand over the thread only because the labyrinth was not random;
it was a **designed structure**.

LLM agents are probabilistic. They say anything plausibly, and they are wrong while sure they are right.
So Theseus **puts probabilistic parts on a deterministic skeleton**. The skeleton is defined by formal specifications, not words,
and those specifications are checked by a **model checker**, not by a person or an LLM.

## What this principle requires

1. **The specification comes first.** For protocols where concurrency or safety is at stake, such as the loop, swarm dispatch, Canon governance, and Petition suspend and resume,
   the TLA+ specification changes first, and the code changes only after the TLC check passes. No protocol changes without a specification.
2. **The Charter is a set of invariants.** Each article of the [Charter](charter.md) exists as a named property inside a specification.
   An unbroken Thread runs from article → property → implementation → execution trace ([Ariadne's Thread](ariadnes-thread.md)).
3. **The implementation must follow the specification.** Rust event names match the action names in the specification. Ledger traces from real runs
   are checked against the specification (trace validation). If the specification and the code disagree, that is a bug.
4. **Machine verification is independent verification.** A specification the model checker has passed gets `verified: process:tlc`.
   An LLM saying "this is correct" is not verification.
5. **User Worlds get the same tools.** When a user project has parts where correctness matters (protocols, state machines, concurrency),
   Theseus proposes formalizing them as a `Specification` concept. The Logician Crew writes and checks the specifications.

## Limits

Formal specifications do not prove everything. A specification is checked **within the limits of its model** (the size of the state space),
and the quality of LLM output itself is not something a specification covers. What Theseus formalizes is **the skeleton around the LLM**.
