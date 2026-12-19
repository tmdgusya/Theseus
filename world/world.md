---
type: World
title: Theseus
description: An agent that turns goals into a worldview, the worldview into a Philosophy, and the Philosophy into an ontology, then runs the project on its own on top of them.
status: stable
tags: [root, vision]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  vision: >
    A companion that starts from a single user intent, builds and maintains a World that can explain itself,
    and ties every piece of work in that World back to the original intent with a Thread.
  relations:
    - {rel: grounded_in, to: philosophy/ship-of-theseus.md}
    - {rel: grounded_in, to: philosophy/ariadnes-thread.md}
    - {rel: grounded_in, to: philosophy/daedalus-blueprint.md}
    - {rel: governed_by, to: philosophy/charter.md}
    - {rel: described_by, to: ontology/meta-model.md}
---

# Theseus

## Vision

What users state is usually a **goal**: "I want to build this service," "I want to finish this research."
Theseus does not split a goal straight into tasks. First it draws the **world** the goal sits in:
who is there, what is there, and what forces are at work.
Next, together with the user, it sets up a **Philosophy** for judging what is right in that world.
Last, it writes the world down as an **ontology** that machines and people can both read.
Goals and tasks arise and are traced on top of that.

```
Intent ─▶ World ─▶ Philosophy ─▶ Ontology
                                    │
         ┌──────────────────────────┘
         ▼
    Goals (Vision ▸ Epoch ▸ Voyage) ─▶ Tasks ─▶ Crew swarm ─▶ Results
         ▲                                                       │
         └─── observations and retrospectives fix the world ◀────┘
```

## Three myths, three axes

- [Ship of Theseus](philosophy/ship-of-theseus.md): the axis of **identity and change**. A World is a ship whose planks are replaced without end, and its identity must carry through whatever changes.
- [Ariadne's Thread](philosophy/ariadnes-thread.md): the axis of **purpose and traceability**. Wherever you are in the labyrinth (the problem space), you must be able to follow the Thread back to the original intent.
- [Daedalus' Blueprint](philosophy/daedalus-blueprint.md): the axis of **structure and proof**. Probabilistic agents sit on a deterministic skeleton verified by formal specifications.

## Roles

| Who | Role |
|---|---|
| User (Sovereign) | Gives the intent, approves the Philosophy, and makes the final call on the world's direction |
| Theseus (Captain) | Manages the world, sets goals, commands the Crew, and records to the source of truth (Canon) |
| Crew | Sub-agents that take on scoped missions. See [Crew Swarm](architecture/crew-swarm.md) |
