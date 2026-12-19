---
type: Decision
title: Theseus improves itself, except for the keel
description: Self-improvement (RSI) is built into the structure. Rigging changes on its own once it passes the gate, hull changes in sovereign mode (default) or in YOLO mode if the user chooses it, and only the sovereign ever changes the keel.
status: stable
tags: [rsi, self-improvement, governance]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T17:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T17:00:00Z"}
  - {by: "process:tlc", at: "2026-12-19T17:00:00Z"}
theseus:
  rationale: >
    The Ship of Theseus is a ship that replaces its own planks. Canon governance, the Ledger, and TLA+ are already the parts self-improvement needs.
    A bad change to the hull (engine code) shakes every judgment after it, so it starts in sovereign mode.
    The user can choose YOLO mode (automatic apply) at any time. The evaluation criteria and specs sit in the keel to prevent reward hacking.
  alternatives:
    - No self-improvement — it repeats the same mistakes and never becomes a ship that gets better with use
    - Everything automatic — if it can change even its evaluation criteria and specs, it slides toward lowering the bar
    - Force YOLO on the hull from the start — let the user choose, but keep sovereign mode as the default
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: produces, to: ../architecture/self-improvement.md}
---

# Theseus improves itself, except for the keel

## Decision

| Layer | Scope | Apply |
|---|---|---|
| Rigging | Role prompts, host API descriptions, procedure library | Automatic once the gate passes |
| Hull | Engine code, policies, new host functions | **Sovereign (default)**: gate + Petition approval · **YOLO (user's choice)**: automatic once the gate passes |
| Keel | Charter, TLA+ specs, evaluation criteria, journal semantics, this mode setting | Always the sovereign's approval |

- The user can change the hull mode at any time through the setting (`self_improve.hull = "sovereign" | "auto"`) or the TUI (`/improve hull auto`).
  Starting in YOLO mode from day one is fine. Theseus can only propose a switch.
- It became law as Charter [Article 8, Keel](../philosophy/charter.md#article-8--keel), and [`spec/SelfImprove.tla`](../../spec/SelfImprove.tla) defines its semantics.

Design: [Self-Improvement](../architecture/self-improvement.md)
