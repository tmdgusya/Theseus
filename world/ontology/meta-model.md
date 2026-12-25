---
type: Ontology
title: Meta-model
description: The core types every World shares, and the Kind mechanism each World uses to define its domain types.
status: stable
tags: [ontology, types, schema]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: depends_on, to: relations.md}
---

# Meta-model

OKF has no fixed list of `type` values. Theseus reserves the **core types** below,
and each World defines its domain types in **Kind** documents.

## 1. Core Types

These types exist in every World. They fall into three layers.

### Identity layer — almost never changes

| type | Meaning | Main `theseus:` fields |
|---|---|---|
| `World` | The root of the World. One per bundle | `vision` |
| `Principle` | Values, axioms, criteria for judgment | `priority` (precedence on conflict) |
| `Charter` | Checkable rules derived from Principles | — |
| `Non-Goal` | What we explicitly will not do | — |
| `Way` | A rule for how work is done from now on, in the user's own words | `said`, `means`, `when`, `said_in` |

### Knowledge layer — describes the world

| type | Meaning | Main `theseus:` fields |
|---|---|---|
| `Kind` | Definition of a domain class (e.g. "Customer", "Paper") | `properties`, `extends` |
| *(Kind name)* | An instance of a Kind. Written as `type: Customer` | properties defined by the Kind |
| `Observation` | An observed fact, research finding, or measurement | `confidence`, `observed_at` |
| `Decision` | A choice and the reasons for it (ADR) | `alternatives`, `rationale` |
| `Risk` | The Minotaur: something that threatens a goal | `likelihood`, `impact` |
| `Artifact` | An external output (code, documents, deliverables). Pointed to with OKF `resource` | — |
| `Specification` | A formal specification (TLA+). `resource` points to the `.tla` file. Passing TLC gives `verified: process:tlc` | `properties`, `model` (constants) |

### Voyage layer — goals and execution

| type | Meaning | Main `theseus:` fields |
|---|---|---|
| `Goal` | A goal. `horizon` sets its level | `horizon`, `state`, `measures`, `due` |
| `Retrospective` | A retrospective after a Voyage or Epoch ends | `outcome` |
| `Crew Role` | Definition of a Crew role | `capabilities`, `reads`, `writes` |
| `Procedure` | A procedure promoted from a successful script. Called from scripts like a host function (rigging) | `signature`, `grade`, `derived_from_runs`, `eval` |
| `Logbook` | The sealed Logbook of one day. Entries by watch; every entry cites its provenance | `date`, `watches`, `sealed_at` |
| `Dream` | The record of one dream, and its morning report. Experience digested, new knowledge, changes awaiting application, interrupted work | `window`, `spent`, `digested_runs`, `outcome` |
| `Improvement` | A change to Theseus itself. Carries a layer (`rigging · hull · keel`) and gate results | `layer`, `gates`, `metrics_before`, `metrics_after`, `motivated_by` (real runs), `practice_evidence` (fantasy), `gate_evidence` (exam runs) |

`Goal.horizon` ∈ `vision | epoch | voyage`
`Goal.state` ∈ `proposed | active | blocked | review | done | abandoned`

`Goal.due` is a date, `YYYY-MM-DD`. `Goal.measures` lists the numbers that say how far the goal is:

```yaml
theseus:
  horizon: epoch
  due: 2027-03-31
  measures:
    - {name: paying_customers, current: 3, target: 10}
    - {name: monthly_revenue, current: 1200, target: 5000, unit: USD}
```

| Field | Meaning |
|---|---|
| `name` | What is counted |
| `current` | Where it stands now, a number. Whoever measures it updates it, as any other change to the Canon |
| `target` | Where it should be, a number. Progress is `current / target`, so choose measures where more is better |
| `unit` | Optional. Shown after the numbers |

A measure is written by hand, so a wrong one is never an error: an entry without a name and two numbers
is shown as the text it is, and the concept stays valid.

A `Way` is written by the host when the user picks it on a card, never by a model:

| Field | Meaning |
|---|---|
| `said` | The whole sentence the user said. A page without it is reported, and holds nobody |
| `means` | Optional. How Theseus takes it, when the sentence alone does not say it |
| `when` | `all work`, or what the work has to be for the rule to hold |
| `said_in` | The message they said it in, `talk/N` |

It is in force while it is `stable` and verified by a human, which only their pick makes it. A crew, a dream
or a mode that works without asking can neither propose nor approve one (`OnlyAPickMakesAWay`). On screen the
type has no name: the heading says "Always".

> **Task is not a Canon type.** Tasks are operational state that changes often, so they live in the Ledger (SQLite).
> When a Task finishes and leaves a result that matters to the world, that result enters the Canon as an Observation, Decision, or Artifact.
> Details are in [Knowledge Store](../architecture/knowledge-store.md).

## 2. Kind — extending the domain ontology

Domain concepts in a user World are defined in `Kind` documents. Each class is itself a concept document.

```markdown
---
type: Kind
title: Customer
description: An organization that pays for the service
theseus:
  extends: ontology/kinds/organization.md
  properties:
    - {name: plan, range: "enum(free, pro, enterprise)", required: true}
    - {name: arr, range: number}
  relations:
    - {rel: part_of, to: ontology/domain.md}
---
```

Instances declare `type: Customer`. When Theseus builds the Index, it matches each `type` against Kind `title`s,
checks `properties` constraints, and records any violations as Observations (warnings).

## 3. Design decisions

- **OWL is not the source of truth.** The Canon is Markdown that people read and edit.
  If formal reasoning becomes necessary, it is projected to RDF/SHACL at the Index stage. This keeps the source of truth separate from the reasoning engine.
- **Add Kinds rather than types.** The core types include only what Theseus's behavior (loop, verification, tracing) depends on.
