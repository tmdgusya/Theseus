---
type: Decision
title: TLA+ formal specs are the foundation
description: Core protocols are specified first in TLA+ and checked with TLC. Charter articles become spec invariants.
status: stable
tags: [formal-methods, tla]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "process:tlc", at: "2026-12-19T00:00:00Z"}
  - {by: "human:owner", at: "2026-12-19T12:00:00Z"}
theseus:
  rationale: >
    A stochastic LLM has to be wrapped in a deterministic skeleton. The skeleton's correctness cannot be guaranteed by prose or a handful of tests.
    A model checker finds counterexamples from concurrency, interruption, and races before people do.
  alternatives:
    - Property-based tests only — they check the implementation but find flaws in the design itself late
    - A theorem prover such as Coq or Lean — stronger guarantees, but far too costly
  relations:
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: produces, to: ../architecture/formal-foundation.md}
---

# TLA+ formal specs are the foundation

The user made the formal foundation the bedrock of Theseus. The [Daedalus' Blueprint](../philosophy/daedalus-blueprint.md) principle and [Charter Article 7](../philosophy/charter.md) came from this decision.
It applies to both Theseus itself and the user's World (confirmed by the user). In user projects, the Logician Crew writes specs and checks them with TLC.
The first two specs (`AgentLoop`, `Canon`) passed TLC. All 4 deliberately injected bugs (mutation) were caught as well.
