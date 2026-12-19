---
type: Decision
title: The execution environment is YOLO
description: Every Crew action (external actions included) runs with the user's permissions, without a sandbox or approval. Restraint is kept by budgets and limits, not permission checks.
status: stable
tags: [execution, permissions, yolo]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T12:00:00Z"}
theseus:
  rationale: The user chose YOLO. Confirmation dialogs kill autonomy. Safety comes from a skeleton verified by formal specs (budgets, interruption, no re-execution) and full traceability. The user also wanted confirmations for external actions removed.
  alternatives:
    - bubblewrap sandbox by default — safe, but heavy friction with builds, toolchains, and network setup
    - Containers — strong isolation, but heavy. Kept as an option for users who want it
  relations:
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: derived_from, to: ../open-questions.md}
---

# The execution environment is YOLO

- **`yolo` mode (default)**: every host call (effect grades `pure · safe · once`) runs right away without confirmation. There is no sandbox.
- **`guarded` mode (optional)**: only the `once` grade (non-idempotent effects such as deploys, sends, payments, remote pushes) goes through a Petition.
- In either mode, external actions are recorded in the Ledger as an intent before they run and are shown in the TUI Log.
- Philosophy approval ([Charter Article 1](../philosophy/charter.md)) is a matter of sovereignty, not permission, so YOLO does not cover it.
- After a crash, the same tool is never silently re-run. A call with a recorded intent but no result is closed with an `interrupted` error result (`Ledger.tla` planned).

This decision resolves open question H2.
