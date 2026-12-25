---
type: Ontology
title: World bundle structure
description: The standard directory layout of the OKF bundle Theseus creates for each user project.
status: stable
tags: [okf, layout]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: part_of, to: meta-model.md}
---

# World bundle structure

One user project = one World = one git repository (or a `world/` directory inside one).

```
<world>/
├── index.md              # okf_version: "0.3", title, description
├── log.md
├── world.md              # type: World — Vision
├── philosophy/           # identity layer. Changes need user verification
│   ├── index.md
│   ├── principles/*.md   # type: Principle
│   ├── charter.md        # type: Charter
│   └── non-goals/*.md    # type: Non-Goal
├── always/rule-N.md      # type: Way. How work is done from now on, in the user's words
├── ontology/             # knowledge layer: domain definitions
│   ├── index.md
│   ├── kinds/*.md        # type: Kind
│   └── relations.md      # World-specific relation vocabulary (optional)
├── atlas/                # knowledge layer: domain instances (one subdirectory per Kind)
│   └── <kind>/*.md       # type: <Kind title>
├── thread/               # voyage layer: goal lineage
│   ├── index.md
│   ├── epochs/*.md       # type: Goal, horizon: epoch
│   └── voyages/*.md      # type: Goal, horizon: voyage
├── decisions/*.md        # type: Decision
├── observations/*.md     # type: Observation
├── risks/*.md            # type: Risk
├── specs/*.md            # type: Specification (resource → *.tla)
├── retros/*.md           # type: Retrospective
└── crew/*.md             # type: Crew Role (when the World overrides the default Crew)
```

- **Concept ID = path** (OKF rule). So moving a file changes its ID.
  Instead of moving a file, Theseus creates a new file and links the old one to it with `superseded_by` ([the plank principle](../philosophy/ship-of-theseus.md)).
- File names use a `kebab-case` slug, with a `2026-12-19-` prefix when the date matters (decisions, observations, retros).
- `.theseus/` is an operational data directory outside the bundle and is not put in git. The Ledger and the Index live there.
