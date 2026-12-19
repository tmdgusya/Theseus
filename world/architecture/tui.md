---
type: Design
title: TUI
description: The terminal interface where the user talks with Theseus, watches the worldview, and refines it.
status: stable
tags: [tui, ux]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: depends_on, to: knowledge-store.md}
---

# TUI

The TUI has two purposes: let the user **watch the worldview grow**, and **design it together** with Theseus.

## Layout

```
┌ Theseus ─ world: acme-saas ─ L1 Pilot ─ budget 42% ──────────────────────────┐
│ [1]World  [2]Thread  [3]Deck  [4]Log                           ⚑ 2 petitions │
├─────────────────────────────────┬────────────────────────────────────────────┤
│ ▾ Philosophy                    │ Goal: Land the first 10 paying customers   │
│   ● Simplicity over features    │ horizon: epoch  state: active   due: 03-31 │
│   ● User data belongs to users  │                                            │
│ ▾ Thread                        │ serves   ▲ Vision: automate small-team ops │
│   ◆ Vision                      │ embodies ● Simplicity over features        │
│   ├ ◇ Epoch: first 10 paying ◀  │ threatened_by ☠ onboarding churn           │
│   │ ├ ○ Voyage: new onboarding  │                                            │
│   │ └ ○ Voyage: pricing test    │ measures paying_customers  3 / 10  ▓▓▓░░░░ │
│   └ ◇ Epoch: …                  │                                            │
│ ▸ Ontology (14 kinds)           │ Crew Scout×2 running · Shipwright×1 review │
├─────────────────────────────────┴────────────────────────────────────────────┤
│ theseus › Two Scouts are researching churn causes in the new onboarding      │
│           Voyage. One pricing-test option conflicts with the 'Simplicity'    │
│           principle, so I raised a Petition.                                 │
│ you ›  _                                                                     │
└──────────────────────────────────────────────────────────────────────────────┘
```

## Views

| View | What it shows |
|---|---|
| **World** | Philosophy, Ontology (Kind tree, instances), concept details and relations. Move between concepts by following relations |
| **Thread** | The Vision ▸ Epoch ▸ Voyage tree, progress, broken Threads, Risk markers |
| **Deck** | Ledger: running Crews, Task queue, Proposals awaiting review, budget |
| **Log** | [Logbook](logbook.md): entries by watch (☀ day · ☾ night). Press `Enter` on a citation to expand the `theseus why` chain. Canon change history and git diffs (plank replacements) are also shown here |
| **Console** | Always-on chat pane at the bottom. Design and give commands in natural language |

## Interaction

- **Petition** (⚑): a request from Theseus for the user's decision. Respond with one of approve, reject, amend, or discuss. Philosophy changes always arrive as Petitions.
- **Proposal review**: view a Canon change proposal as a diff and approve or reject it. The user's approval is recorded as `verified: human:*`.
- **Slash commands**: `/genesis`, `/goal`, `/why <concept>` (show the reasoning by following the Thread), `/history <concept>` (plank replacement history), `/autonomy L0|L1|L2`, `/reindex`
- The user may edit the Canon directly in an editor. Theseus detects the change in the Sense step and takes it in.

## Visual identity: a black sail across the moon

Mock-up: [docs/tui.html](../../docs/tui.html)

The face of the TUI is a galley passing in front of a huge moon half sunk below the horizon. The grandeur comes from contrast, scale, and slowness.

- **The ship stays black.** The ship is drawn as a silhouette with no midtones, and it must read by shape alone against the moon and its reflection. The only color is the labyrinth pattern on the sail (the red Thread).
- **One brightness field, four renderers.** The scene is a pure function that returns a brightness of 0–1 for each coordinate. A renderer turns that brightness into characters.
  - Braille `⣿`: 2×4 dots with ordered dithering. The default for the departure screen.
  - Blocks `▀▄░▒▓█`: half-cell resolution. Used for the header and small screens.
  - Shaded ASCII `@%#*+=-:.`: for environments without Unicode.
  - Silhouette `█`: two values only.
- **Three colors.** Background, ink, and the red Thread. There are five palettes: Aegean (default), Labyrinth, Minotaur, Ariadne (light terminals), and Athena. Each World can pick one.
- **Status uses the same grammar.** █ active · ▒ review · ░ done/idle. Progress and budget bars are drawn with block density too.
- **Motion.** Only the moonlit ripples, the stars, and the oars move, at no more than 10 frames per second. With `ui.motion = false`, a still frame is drawn.
- **Genesis builds the ship.** Each time a step of the world-creation conversation ends, one part of the ship is built. The order is intent → hull, worldview → oars and shields, Philosophy → mast, Minotaur → the eye on the bow, Vision → sail. On ratification the moon fills and the pattern lights up.
- **Implementation.** The `theseus-tui::art` module implements the same field function and renderers in Rust and writes directly to a ratatui `Buffer`. Without truecolor it approximates with 256 colors. If the screen is smaller than 80×24, the departure screen is skipped.
