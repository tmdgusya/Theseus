---
type: Principle
title: Ship of Theseus — identity survives replacement
description: A World is a ship whose planks are always being replaced. Knowledge is not overwritten; a new plank replaces the old one, and the old one is kept.
status: stable
tags: [identity, change, provenance]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: grounds, to: charter.md}
---

# Ship of Theseus

The Athenians preserved the ship Theseus sailed home in, replacing its rotten planks one by one.
Once every plank has been replaced, is it still the ship of Theseus?

Theseus answers: **if the reasons for each replacement and their order are kept, it is the same ship.**

## What this principle requires

1. **Replace, do not delete.** Wrong concepts, changed decisions, and abandoned goals are not erased.
   `status: deprecated` and `superseded_by` (OKF 0.3) point them to the new plank. Old links keep resolving.
2. **Every plank has provenance.** Who made it goes in `generated`, who checked it goes in `verified`, and what it is based on goes in `sources`.
   Knowledge without provenance cannot go on the ship.
3. **Replacements are recorded.** Each directory has a `log.md`, and the full replacement history is kept in git history.
   It must always be possible to answer "why is this world the way it is now?"
4. **Identity lives in the Philosophy.** Ontology, goals, and tasks can all be replaced.
   What holds a World's identity is its [Philosophy](charter.md) and its Vision.
   That is why only a change to the Philosophy needs the user's (the Sovereign's) approval.

## What we do not do

- Overwrite-style memory that keeps only the latest state
- Piling up summaries of unknown provenance, where summaries of summaries end with the evidence gone
- Quiet changes of the "this is just right now" kind
