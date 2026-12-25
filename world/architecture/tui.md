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

## Status (build)

As of commit `83f8488` (2026-12-19), `theseus tui` (or a bare `theseus` on a terminal) opens the World, Thread, Deck and Log views and the Console on the real Ledger and World.

- Models (2026-12-25): `/models` connects one (alias, provider, key or sign-in, model), by the state machine of [`Connect.tla`](../../spec/Connect.tla). The rule under the header always says which models `deep` and `fast` are, in red with the reason when one cannot be called; a goal is refused with that reason. This is not in the design below.
- Built: Petition cards with `y` `n` `e` `d`; the Log view by watch, with `Enter` on a citation; corrections with `c` (see [Logbook §6](logbook.md)); the departure splash with four renderers and five palettes; the emblem that moves only while work runs. The TUI reads the Ledger over a read-only connection and polls it, so it shares no state with the engine.
- Console commands that exist: a plain line sets a goal (a new Task, run by the role from `--role`), `/dispatch`, `/why <exec/N | petition/N | log/N | task/N | concept>`, `/log seal [YYYY-MM-DD]`, `/dream` (where the keeper stands), `/dream now|off|on`, and `/help`.
- The keeper: the TUI keeps the ship while it is open, unless another process holds the keeper lock ([Dreaming](dreaming.md)). The Console prints what the keeper says: its notes at start, a dream's waking, and a dream that gave way. When another process keeps the ship, the Console says `<holder> keeps this ship: it dreams and gates crews; /dream goes to it`, and `/dream now|off|on` is sent to that keeper as an order. Using the Console, answering a Petition, or asking for a correction tells the keeper that the sovereign is aboard. After 5 minutes with none of these, it hears that they left.
- Not built: `/genesis`, `/goal` (a plain line does this), `/history`, `/autonomy` (use `--autonomy`), `/reindex`, Proposal review, Canon change history and git diffs in the Log view, and the Genesis sequence that builds the ship. The `ui.motion` setting is the `--no-motion` option. Since `d6e5c8b` the header meters today's spend against the daily cap (a bar only when a cap is set; dream spend marked ☾; red only when the cap is reached), and the Deck shows spend per execution, run and Task and why a run stopped for budget.

## Layout

```
┌ Theseus ─ world: acme-saas ─ L1 Pilot ─ budget 42% ──────────────────────────┐
│ [1]World  [2]Thread  [3]Deck  [4]Log                           ⚑ 2 need you  │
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
| **Deck** | Ledger: what needs you first, each Petition a card with its whole question; then running Crews, the Task queue, Proposals awaiting review. Spend per execution, run and Task, and budget stops |
| **Log** | [Logbook](logbook.md): entries by watch (☀ day · ☾ night). Press `Enter` on a citation to expand the `theseus why` chain. Canon change history and git diffs (plank replacements) are also shown here |
| **Console** | Always-on chat pane at the bottom. Design and give commands in natural language |

## Interaction

- **Petition** (⚑): a request from Theseus for the user's decision. Respond with one of approve, reject, amend, or discuss: on the Deck `y` `n` `e` `d` start the answer, `Enter` sends it, and an answer is final. Everywhere in the TUI a Petition waiting on the user reads "needs you". Philosophy changes always arrive as Petitions.
- **Proposal review**: view a Canon change proposal as a diff and approve or reject it. The user's approval is recorded as `verified: human:*`.
- **Slash commands**: `/genesis`, `/goal`, `/why <concept>` (show the reasoning by following the Thread), `/history <concept>` (plank replacement history), `/autonomy L0|L1|L2`, `/reindex`
- The user may edit the Canon directly in an editor. Theseus detects the change in the Sense step and takes it in.

## Visual identity: a black sail across the moon

Mock-up: [docs/tui.html](../../docs/tui.html)

The face of the TUI is a galley passing in front of a huge moon half sunk below the horizon. The grandeur comes from contrast, scale, and slowness.

- **The ship stays black.** The ship is drawn as a silhouette with no midtones, and it must read by shape alone against the moon and its reflection. The only color is the labyrinth pattern on the sail (the red Thread), on the departure screen; the header emblem on the work screens is drawn without it.
- **One brightness field, four renderers.** The scene is a pure function that returns a brightness of 0–1 for each coordinate. A renderer turns that brightness into characters.
  - Braille `⣿`: 2×4 dots with ordered dithering. The default for the departure screen.
  - Blocks `▀▄░▒▓█`: half-cell resolution. Used for the header and small screens.
  - Shaded ASCII `@%#*+=-:.`: for environments without Unicode.
  - Silhouette `█`: two values only.
- **Three colors.** Background, ink, and the red Thread. On the work screens red means "act now" and nothing else: a Petition, a failure, a broken Thread, a correction. The cursor is the one reversed row and keeps a red glyph red; what is chosen but not under the cursor sits on the palette's surface color. There are five palettes: Aegean (default), Labyrinth, Minotaur, Ariadne (light terminals), and Athena. Each World can pick one.
- **Status uses the same grammar.** █ active · ▒ review or waiting · ░ done · ✗ failed. A settled concept carries no mark, so the eye goes to drafts (▒). Progress and budget bars are drawn with block density too.
- **Motion.** Only the moonlit ripples, the stars, and the oars move, at no more than 10 frames per second: on the departure screen, and in the header emblem only while an execution is running. At rest nothing is redrawn. A new logbook entry, Petition, or execution status arrives with a brief mark that settles in four steps (`█▓▒░`, about a second); what a key does shows at once. With `ui.motion = false`, still frames are drawn and an arrival keeps a static `•` until it has been seen.
- **Genesis builds the ship.** Each time a step of the world-creation conversation ends, one part of the ship is built. The order is intent → hull, worldview → oars and shields, Philosophy → mast, Minotaur → the eye on the bow, Vision → sail. On ratification the moon fills and the pattern lights up.
- **Implementation.** The `theseus-tui::art` module implements the same field function and renderers in Rust and writes directly to a ratatui `Buffer`. Without truecolor it approximates with 256 colors. If the screen is smaller than 80×24, the departure screen is skipped.
