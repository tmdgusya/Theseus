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

`theseus tui` (or a bare `theseus` on a terminal) opens on the conversation, with the World, Thread, Deck and Log views behind it, on the real Ledger and World. First built at `83f8488` (2026-12-19); the conversation became the home screen on 2026-12-25.

- Built: the opening screen and the conversation (see [First entry](#first-entry)); the box on every view; the list of commands `/` opens; Petition cards answered with `←→` and `Enter`; the Log view by watch, with `Enter` on a citation; corrections with `Ctrl+E` (see [Logbook §6](logbook.md)); four renderers and five palettes (`Ctrl+T`). The TUI reads the Ledger over a read-only connection and polls it, so it shares no state with the engine.
- What is written is drawn (see [What is written](#what-is-written)): Markdown in the conversation, on the Deck and in the Log, pictures in the conversation. Not built: pictures in the message the user sends, SVG, moving pictures (the first frame is shown).
- What the box takes: a plain line talks with Theseus, `/task <goal>` sets a goal without talking first (run by the role from `--role`), `/start task/N` and `/later task/N` decide an offer, `/stop task/N` stops a Task that is at work, `/stop` stops an answer, `/new` begins a new conversation, `/dispatch`, `/why <exec/N | petition/N | log/N | task/N | concept>`, `/log seal [YYYY-MM-DD]`, `/dream` (where the keeper stands), `/dream now|off|on`, `/models`, and `/help`.
- Models: `/models` connects one, by the state machine of [`Connect.tla`](../../spec/Connect.tla) (see [Connecting a model](#connecting-a-model)). A message, an offer's start and `/task` are refused with the reason, and nothing is recorded, while no model they may use can be called. A first goal can be talked over without a model, because its questions are fixed; the agreement is refused the same way, and the card stays.
- The keeper: the TUI keeps the ship while it is open, unless another process holds the keeper lock ([Dreaming](dreaming.md)). The conversation shows a dream's waking and a dream that gave way; what the keeper goes without is said by `/dream`, not on the first screen. When another process keeps the ship, `/dream` names it, and `/dream now|off|on` is sent to that keeper as an order. Sending a message, answering a Petition, or asking for a correction tells the keeper that the sovereign is aboard. After 5 minutes with none of these, it hears that they left.
- The first goal: on a World nobody has written yet, the first message opens three short questions and one card ([Genesis](cultivation-loop.md)). `↑↓` and `Enter` pick; a typed line answers the open question, unless it ends in a question mark. At the card typing decides nothing: only "Looks right, start" agrees, and only to the version on screen. `/genesis` goes on with an agreement that was interrupted; the next start does so by itself. The opening screen names the project. On a branch without the project's World it says which branch has it, and until the first goal is stated the TUI writes no file.
- Not built: `/goal` (`/task` does this), `/history`, `/autonomy` (use `--autonomy`), `/reindex`, Proposal review, Canon change history and git diffs in the Log view. The `ui.motion` setting is the `--no-motion` option. Since `d6e5c8b` the header meters today's spend against the daily cap (a bar only when a cap is set; dream spend marked ☾; red only when the cap is reached), and the Deck shows spend per execution, run and Task and why a run stopped for budget.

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

## First entry

Mock-up: [docs/tui-chat.html](../../docs/tui-chat.html)

A person who opens Theseus must see at once that they can talk to it.

- **There are no modes.** Letters always go to the box, on every view and from the first key, even while the opening plays. Views move with keys that type nothing: arrows, `Enter`, `Tab`, `F1` to `F5`, `Esc` back to the conversation. Pasted lines are typed, never sent.
- **The box is the brightest object.** It has the only heavy frame and says "Talk to Theseus". The scene above it is dimmed.
- **Ariadne's thread ends in the box.** It leaves the ship, runs once to the corner of the box (1.4 seconds), and goes on down the margin of the conversation. Intent begins with the user, so the user holds that end. It is red on the opening screen, where the first message is what to do next, and dim once the talk is under way.
- **Theseus speaks first**, says what a message does, and offers three examples. When a Petition is open, it says so there instead.
- **The ship sails off** over the top when the first message is sent, and the box settles at the bottom.

Until a model is connected, Theseus says that instead, in red, and names `/models`.

The conversation is read from the Ledger, so it is there again when the bridge is reopened. How it works is in [Conversation](conversation.md). On the screen:

- An answer shows as it is given. The oars beside it row while Theseus thinks or looks something up, and `Esc` stops it.
- Work Theseus offers is a card (`◇`) with what it serves and two choices, "Start it" and "Not yet". `←→` picks one and `Enter` does it. Nothing is picked at first, so a stray `Enter` starts nothing. A started card shows its crew at work, a plank for each step, and the result comes back below it. While it is at work its one choice is "Stop it", which ends that Task and no other. The first arrow never lands on a stop while there is anything else to choose. On the Deck, `Enter` on work under way writes `/stop task/N` in the box, and a second `Enter` sends it.
- Work that was cut short when Theseus was closed goes on when it is opened again, and a line says which. Closing with work under way says so first.
- A Petition that waits is a card too: "Answer" opens it on the Deck, "Talk it over" asks about it and leaves it open.

### What is written

Theseus and its crew write Markdown, and the bridge draws it. What the user typed is shown as it was typed.

- **Weight does what colour does elsewhere.** Headings and strong words are bold, emphasis is italic, and code lies on the surface color, plain, where a choice is bold. In a code block a keyword is bold and a comment dim. Red still means "act now" and nothing else.
- **Tables, lists, quotes and lines are dim strokes.** A table wider than the conversation wraps its cells, and one that still does not fit is told row by row, each cell behind its heading.
- **Nothing written is lost.** Text that is not quite Markdown stays on screen as written. One exception: `**` that a language with glued particles leaves open (`**word(gloss)**` right before a Korean particle) is read as the bold it was meant to be.
- **A link says where it goes**, beside its words, and terminals that can (OSC 8) open it. An address, a mail address and a file that exists are linked; nothing else is.
- **A picture is the picture where the terminal can draw one** (kitty graphics, iTerm2, sixel). Anywhere else it is a brightness field like the opening scene, drawn in ink by the renderer in use. `![what it shows](path)` shows a file of the project, at most 20 rows high, its description dim below it, and it scrolls with the text.
- **The bridge calls on nobody.** A picture on the web is named and linked, not fetched: an answer must not make the user's machine reach out. One that is missing or cannot be drawn says why in its place.
- **Asking is enough.** "Show me the logo" works: the role `theseus` knows that it can show pictures.

### Connecting a model

- **The box says which models `deep` and `fast` are**, on its lower edge, on every view: dim when all is well, red with the reason in two or three words when one cannot be called.
- **`/models` borrows the box.** The steps (alias, provider, key or sign-in, model) take the place of the conversation, with the rows to pick from right above the box, and what a step asks for is typed in the box: a filter, a setting, a key shown as dots. `Enter` picks, `Esc` steps back, `Tab` keys a provider anew. `F1` to `F5` leave at once, and `Ctrl+C` and `Ctrl+T` do what they always do.
- **What was half typed waits.** `/models` may stand behind a message, as after one that was refused: the message is in the box again when the flow is over. Right behind a word, `/models` may be the end of a path, so it counts there only while Theseus cannot answer.
- **A pasted key goes into the line that asks for it, or nowhere.** It never reaches the conversation or the Ledger.

## Views

| View | What it shows |
|---|---|
| **World** | Philosophy, Ontology (Kind tree, instances), concept details and relations. Move between concepts by following relations |
| **Thread** | The Vision ▸ Epoch ▸ Voyage tree, progress, broken Threads, Risk markers |
| **Deck** | Ledger: what needs you first, each Petition a card with its whole question; then running Crews, the Task queue, Proposals awaiting review. Spend per execution, run and Task, and budget stops |
| **Log** | [Logbook](logbook.md): entries by watch (☀ day · ☾ night). Press `Enter` on a citation to expand the `theseus why` chain. Canon change history and git diffs (plank replacements) are also shown here |
| **Chat** | Where the TUI opens: what was said, scrolled with `↑↓`, `PgUp` and `PgDn`. The box under it stays on every view |

## Interaction

- **Petition** (⚑): a request from Theseus for the user's decision. Respond with one of approve, reject, amend, or discuss: on the Deck `←→` picks one and `Enter` fills it into the box, a second `Enter` sends it, and an answer is final. The first choice only shows why it was asked, so a stray `Enter` decides nothing. Everywhere in the TUI a Petition waiting on the user reads "needs you". Philosophy changes always arrive as Petitions.
- **Proposal review**: view a Canon change proposal as a diff and approve or reject it. The user's approval is recorded as `verified: human:*`.
- **Slash commands**: `/genesis`, `/goal`, `/why <concept>` (show the reasoning by following the Thread), `/history <concept>` (plank replacement history), `/autonomy L0|L1|L2`, `/reindex`
- The user may edit the Canon directly in an editor. Theseus detects the change in the Sense step and takes it in.

## Visual identity: a black sail across the moon

Mock-up: [docs/tui.html](../../docs/tui.html)

The face of the TUI is a galley passing in front of a huge moon half sunk below the horizon. The grandeur comes from contrast, scale, and slowness.

- **The ship stays black.** The ship is drawn as a silhouette with no midtones, and it must read by shape alone against the moon and its reflection. The only color is the labyrinth pattern on the sail (the red Thread), on the opening screen.
- **One brightness field, four renderers.** The scene is a pure function that returns a brightness of 0–1 for each coordinate. A renderer turns that brightness into characters.
  - Braille `⣿`: 2×4 dots with ordered dithering. The default.
  - Blocks `▀▄░▒▓█`: half-cell resolution.
  - Shaded ASCII `@%#*+=-:.`: for environments without Unicode.
  - Silhouette `█`: two values only.

  Pictures in an answer go through the same renderers where the terminal cannot draw them.
- **Three colors.** Background, ink, and the red Thread. On the work screens red means "act now" and nothing else: a Petition, a failure, a broken Thread, a correction. The cursor is the one reversed row and keeps a red glyph red; what is chosen but not under the cursor sits on the palette's surface color, in bold. Code sits on it too, plain. A picture the terminal draws itself keeps its own colors: it is evidence, not interface. There are five palettes: Aegean (default), Labyrinth, Minotaur, Ariadne (light terminals), and Athena. Each World can pick one.
- **Status uses the same grammar.** █ active · ▒ review or waiting · ░ done · ✗ failed. A settled concept carries no mark, so the eye goes to drafts (▒). Progress and budget bars are drawn with block density too.
- **Motion.** On the opening screen the moonlit ripples, the stars, the oars and the thread move, at no more than 10 frames per second. On the work screens only the oars row, beside `N running` and beside an answer being given, and only while either lasts. At rest nothing is redrawn. A new logbook entry, Petition, or execution status arrives with a brief mark that settles in four steps (`█▓▒░`, about a second); what a key does shows at once. With `ui.motion = false`, still frames are drawn and an arrival keeps a static `•` until it has been seen.
- **Genesis gathers the World.** The ship is Theseus and is there from the start; what comes to be is the user's World, so Genesis draws a globe. Dots stream in from both sides and become a turning globe, each answer sends another stream and lights the land, and the agreement sends rings of light outward before the globe leaves. It never holds anyone up: `Enter` cuts the show short. The globe gives way before the question does on a small terminal, and stands still with motion off. Mock-up: [docs/tui-chat.html](../../docs/tui-chat.html).
- **Implementation.** The `theseus-tui::art` module implements the same field function and renderers in Rust and writes directly to a ratatui `Buffer`. `theseus-tui::pictures` reads pictures on a thread of its own and draws them with `ratatui-image`, or through `art`; `ui::md` lays out Markdown. Without truecolor it approximates with 256 colors. On a small terminal the ship gives way first; the greeting and the box stay down to 40×12.
