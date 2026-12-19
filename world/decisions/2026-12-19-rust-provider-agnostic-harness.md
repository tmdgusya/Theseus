---
type: Decision
title: Build our own provider-agnostic harness in Rust
description: The implementation language is Rust. LLM access goes only through our own Harness Engine (a pi-style structure) that is not tied to any vendor.
status: stable
tags: [rust, harness, llm, provider-agnostic]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  rationale: >
    The essence of Theseus is orchestration: loops, verification, tracing. The harness is the product.
    To enforce the Charter's invariants (Proposal-only writes, approval gates, budgets) inside the loop, we have to hold the loop ourselves.
    A World is a ship that lives for years, so its identity cannot be entrusted to one model vendor. The model, too, is a plank to be swapped.
  alternatives:
    - Build on a specific vendor's SDK or agent framework — fast, but loses both control of the loop and vendor independence
    - Use the existing TS harness (pi) as is — the design is excellent, but it is hard to make a single-binary Rust daemon, swarms, and Charter gates first-class. Taking its structure as a reference is enough
    - Depend on a single general-purpose Rust LLM crate — when its event model, handoffs, or cost tracking differ from what Theseus needs, workarounds pile up
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: produces, to: ../architecture/harness-engine.md}
---

# Build our own provider-agnostic harness in Rust

- **Language**: Rust (tokio). The TUI uses ratatui.
- **LLM access**: our own [Harness Engine](../architecture/harness-engine.md), modeled on the layer structure of [pi](https://github.com/badlogic/pi-mono).
  A provider is only an adapter. Anthropic, OpenAI, Google, OpenRouter-style services, and local runtimes (Ollama, llama.cpp, vLLM) are treated as equals.
- **The model is a plank too** ([Ship of Theseus](../philosophy/ship-of-theseus.md)): the model must be swappable even within one session,
  and if any vendor disappears, the World and its records (transcripts included) must still be readable and continue.
- **The loop stays in our hands**: Charter gates, budgets, and Proposal-only writes are enforced by harness hooks ([Charter](../philosophy/charter.md)).

This decision resolves Q1 in [Open Questions](../open-questions.md).
