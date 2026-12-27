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

`theseus tui` (or a bare `theseus` on a terminal) opens on the conversation, with the Work, History and Knowledge views behind it, on the real Ledger and World. First built at `83f8488` (2026-12-19); the conversation became the home screen on 2026-12-25.

- Built: the opening screen and the conversation (see [First entry](#first-entry)); the box on every view; the list of commands `/` opens; Petition and Proposal cards decided with `←→` and `Enter`; Work with a row for each piece of work under the goal it serves, and each row opening as a session; History in one list by day; pages of the World and their history from git, read whole; corrections with `Ctrl+E` (see [Logbook §6](logbook.md)); four renderers and five palettes (`Ctrl+T`). The TUI reads the Ledger over a read-only connection and polls it, so it shares no state with the engine.
- What is written is drawn (see [What is written](#what-is-written)): Markdown wherever Theseus or its crew wrote it, pictures in the conversation. Pictures the user sends are drawn under the message.
- What the box takes: a plain line talks with Theseus. The commands do the same, and `/` lists them:
  - Work: `/task <goal>` (without talking first, by the role from `--role`), `/start` and `/later` for an offer, `/stop`, `/stop task/N`, `/stop all`, `/resume`, `/again`, `/dispatch`.
  - Decisions: `/answer`, `/proposals`, `/approve`, `/reject`, `/goal`, `/autonomy`, `/genesis`.
  - Reading: `/open <view>`, `/language [ko|en|auto]`, `/read`, `/history`, `/why <exec/N | petition/N | proposal/N | offer/N | log/N | task/N | concept>`, `/budget`, `/crew`, `/fonts`, `/help`.
  - The talk and the ship: `/new`, `/back`, `/models`, `/dream` (where the keeper stands), `/dream now|off|on`, `/log seal [YYYY-MM-DD]`, `/improve`, `/improve hull auto|sovereign`, `/fonts install|set|undo`.
- A command works in the box of a question that is talked over, too. `Enter` on a half-typed command fills it in, and `Enter` again runs it. A line that starts with a path is talk.
- Models: `/models` connects one, by the state machine of [`Connect.tla`](../../spec/Connect.tla) (see [Connecting a model](#connecting-a-model)). While no model they may use can be called, a message, an offer's start and `/task` are refused and nothing is recorded; a refused message is kept and sent once a model is connected. With `--model`, the box names that model and says when it cannot be called. A first goal can be talked over without a model, because its questions are fixed; the agreement is refused the same way, and the card stays.
- The keeper: the TUI keeps the ship while it is open, unless another process holds the keeper lock ([Dreaming](dreaming.md)). The conversation shows a dream's waking and a dream that gave way; `/dream` says in plain words whether it is on, when it runs next, what it has spent and what it goes without; none of that is on the first screen. When another process keeps the ship, `/dream` names it, and `/dream now|off|on` is sent to that keeper as an order. Sending a message, answering a Petition, or asking for a correction tells the keeper that the sovereign is aboard. After 5 minutes with none of these, it hears that they left.
- The first goal: on a World nobody has written yet, the first message comes back with "Is this your first goal?", and a pick opens three short questions and one card. `Esc` steps back, and "Start over" or `/new` drops the goal until it is agreed to. Without a model the card connects one and goes on by itself ([Genesis](cultivation-loop.md)). `↑↓` and `Enter` pick; a typed line answers the open question, unless it asks something. People leave the question mark out, so a line that begins or ends like a question counts as one, and where it may be either the bridge asks which. Words typed at the card come back with the card's lines under them as choices; picking a line puts the words into the box, to be trimmed before they go in. Typing decides nothing: only "Looks right, start" agrees, and only to the version on screen. `/genesis` goes on with an agreement that was interrupted; the next start does so by itself. The opening screen names the project. On a branch without the project's World it says which branch has it, and until the first thing is said to Theseus the TUI writes no file. With a model connected, a question or "No, just talking" goes to Theseus and is answered, also while a question of the first goal is open ([Before there is a World](conversation.md#before-there-is-a-world)). On the card each line stands under the question it answers, with what it holds for: all work here from now on, or this goal only. Picking a line changes its words or what it holds for. When an answer is newer than the card and the two do not fit on the screen, the card folds to one line and "Show the card"; nothing can be agreed to while it is folded. The goal, each answer and the agreement stand in the talk where they happened. The card says how many pages an agreement writes, in which folder, and where they are committed.
- Fonts: when a character the bridge prints has no font on this computer, the opening screen offers once, in the row of the last example, to install D2Coding and Cascadia Mono (pinned by SHA-256, into the user's own font folder, recorded in `fonts.jsonl`). Nothing is written before the pick, and "Not now" is remembered. Over SSH it says that the fonts belong on the other computer; in a container, in WSL and where it cannot be checked it stays quiet. A test reads every character out of the sources, so a new sign without a font fails.
- Korean letters: a terminal gives each two columns of its own font, which are wider than the letter in most fonts, so another font to fall back on does not close the gap. Theseus makes a copy of D2Coding whose letters are as wide as two columns. The bridge offers it once, on the opening screen for a Korean locale and otherwise after the first message with Korean in it, and changes nothing until the person has seen the exact change and picked it. For foot, kitty and Alacritty that is a fontconfig file only that terminal heeds; for Ghostty, marked lines in its settings, with a copy kept. `/fonts undo` takes it all back. Once it is set, nothing is offered again. A terminal that goes by another name in `TERM` is known by the programs that started Theseus. For other terminals it only says what to do by hand, where that is known.
- Not built: `/reindex`. The `ui.motion` setting is the `--no-motion` option. Since `d6e5c8b` the header meters today's spend against the daily cap (a bar only when a cap is set; dream spend marked ☾; red only when the cap is reached), and `/why` shows spend per execution, run and Task and why a run stopped for budget.

## Layout

```
  Theseus · Write the pasta chapter and 1 more        ╱╱╱ 1 working  ⚑ 1 needs you
   Chat   Work   History   Knowledge
  ────────────────────────────────────────────────────────────────────────────────
   Your goals, and what Theseus does for each. Enter opens one to see into it.

  Needs you 1
   ⚑ Dried pasta only, or fresh as well?
     Dried   Both   Something else…   Talk it over   Why it asks

   A cookbook anyone can follow
   ▒ Write the pasta chapter                                      needs you · 8 s
   █ Add metric units to every recipe                             working · 4 min
       Running make check
   ░ Fix the broken links                                         done 14:02

   One layout for every recipe · nothing was started for it yet

  ┏━ Talk to Theseus ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
  ┃ ›  Type a message, or / for commands                                           ┃
  ┗━ pilot · asks outside your goals · Shift+Tab ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
  Enter open  ↑↓ move  ←→ choose                              Tab views  Ctrl+C quit
```

## First entry

Mock-up: [docs/tui-chat.html](../../docs/tui-chat.html)

A person who opens Theseus must see at once that they can talk to it.

- **There are no modes.** Letters always go to the box, on every view and from the first key, even while the opening plays. Views move with keys that type nothing: arrows, `Enter`, `Tab`, `F1` to `F5`, `Esc` back to the conversation. `Alt+Enter` starts a new line; pasted text keeps its lines and is never sent by itself. `Esc` clears the box, and `↑` right after it brings the words back. `Ctrl+C` with unsent words asks once.
- **The box is the brightest object.** It has the only heavy frame and says "Talk to Theseus". The scene above it is dimmed.
- **Ariadne's thread ends in the box.** It leaves the ship, runs once to the corner of the box (1.4 seconds), and goes on down the margin of the conversation. Intent begins with the user, so the user holds that end. It is red on the opening screen, where the first message is what to do next, and dim once the talk is under way.
- **Theseus speaks first**, says what a message does, and offers three examples. When a Petition is open, it says so there instead.
- **The ship sails off** over the top when the first message is sent, and the box settles at the bottom.

Until a model is connected, Theseus says that instead, once and as the thing to do next: `Enter` on the empty box opens `/models`.

The conversation is read from the Ledger, so it is there again when the bridge is reopened. How it works is in [Conversation](conversation.md). On the screen:

- An answer shows as it is given. The oars beside it row while Theseus thinks or looks something up, and `Esc` stops it. A stopped or cut answer keeps its words, marked unfinished; the model is never given them as an answer. When another window answers, the bridge names it.
- **Choosing works one way on every card**, in the talk and in Work. Nothing is picked at first, so a stray `Enter` decides nothing. `←→` picks, and from then on `↑↓` moves in the card too, until `Esc` leaves it. In the talk the arrows begin at the card the newest answer put up or was about; one that is red has `F3` as well.
- Work Theseus offers is a card (`◇`) with what it serves and two choices, "Start it" and "Not yet". Above them it shows what its crew is told, in two groups with a bare row around each: the quotes under `you said`, and what Theseus adds under `Theseus also tells the crew`, a `•` for each line, with a bare row after one that needs several. The names are dim and stand once, and a long line goes on under its first letter. Once it is started, whoever started it, it has no card. Its name stands over the answer that is about it, `↳ Write the pasta chapter · 4 min`, and again over what it came to, `↳ Write the pasta chapter · done`: what is far apart is found together by its name. An answer without `↳` is about no work. While somebody is on it the row says for how long, else `asks below`, `waits its turn` or how it ended. `←→` picks the name and `Enter` shows that work in the panel, while the talk and the cursor stay where they are. `Enter` once more opens its page, where all its crew was told, "Stop it" and "Why" are; `Esc` comes back. Where there is no panel, the first `Enter` opens the page. Work that was cut off and work with parts to start keep a card, for somebody has to decide there. An offer and a question keep their cards. What Theseus offers to tell a crew is a card of its own, before and after the pick, and how far a word came stands on the page. Whoever scrolled up keeps their place when a card above it becomes shorter or longer. `/task` work and the first goal stand in the conversation in the same way, from start to result.
- Beside the box stands only the card of what the answer before offered, once. Other open offers stay where they were made, and are listed under Work with "Start it" and "Not yet". An offer that a newer one replaced is dim, has no buttons, and says what took its place.
- The card of work for a crew that only plans says "it plans the work, and starts what it plans". While the parts are at work, a line counts them: under way, in line, for you to start. Those for you to start stand on one card near the box, by name, with one button for all ([Parts](conversation.md#parts-of-started-work)). "Show its parts" opens the work with every part by name, and what one that has not started waits for: after "Read the messages", for you to start, for your answer, until a crew is free.
- Work that was cut off when Theseus was closed goes on when it is opened again, and a line says which. Closing with work under way says so first. A card has Continue only when its work could not go on, with the reason.
- A Petition that waits is a card too: pick one of its own answers, write another, or talk it over, which leaves it open. A picked answer is final; one you write is shown once more before it is sent.
- A change to the World that waits is a card as well: the one the newest message is about, else the first. "Read it" opens it.
- What the user wants to hold from now on goes on a card of its own, with their whole sentence, `I take it as: …` when Theseus adds words, and the button `Always`. Knowledge lists these under `Always` ([Conversation](conversation.md#what-holds-from-now-on)).
- A rule that only a page says holds nothing: one card names all of them, and the user picks. A rule whose page was changed or taken away goes on as it was picked, and a card offers to put the page back, take its new words, drop the rule or leave the page.
- Everything here can also be asked for in plain words: Theseus offers it on a card, and only a pick does it. What only shows something opens by itself, and `Esc` goes back.

### How much Theseus does by itself

The name of the mode (ask, pilot, auto, yolo) is always on the box, in its own colour, never the thread's. While [the shield](../decisions/2026-12-26-shield-for-crews.md) is up, `shield` stands beside it; with the shield off, or on and not to be had, nothing does. `Shift+Tab` goes to the next one, and [asks before yolo](conversation.md#the-question-before-yolo), above the box. In yolo the whole box takes the colour. Yolo covers only what this window's own answers offered; what another window or `theseus say` offered waits for you. What each mode does is in [Conversation](conversation.md).

### What the bridge says

Its own words are in the language of whoever reads them ([Conversation](conversation.md#the-language-of-the-bridge)). They are laid out by the columns they take, and a Hangul syllable takes two: buttons that do not fit go to the next row, and a hint gives way before a more important one does, in every language at 60 columns as at 120.

### What is written

Theseus and its crew write Markdown, and the bridge draws it. What the user typed is shown as it was typed.

- **Weight does what colour does elsewhere.** Headings and strong words are bold, emphasis is italic, and code lies on the surface color, plain, where a choice is bold. In a code block a keyword is bold and a comment dim. Red still means "act now" and nothing else.
- **Tables, lists, quotes and lines are dim strokes.** A table wider than the conversation wraps its cells, and one that still does not fit is told row by row, each cell behind its heading.
- **Nothing written is hidden.** The title of a link, an address nothing leads to and an HTML comment stay on screen, dim. What cannot be seen (control characters, marks that turn the writing direction) is left out before anything is drawn. A change to the World is approved as it is written: its lines are shown as text, with their marks and with such characters spelled out. Only the reason given for it is Markdown.
- **What is not quite Markdown is shown as written.** Text that is not quite Markdown stays on screen as written. One exception: `**` that a language with glued particles leaves open (`**word(gloss)**` right before a Korean particle) is read as the bold it was meant to be.
- **A page of the World is laid out for reading.** Its paragraphs fill the width whatever lines they were broken into, and a link to another page is its words alone.
- **A link says where it goes**, beside its words, and terminals that can (OSC 8) open it. An address, a mail address and a file that exists are linked; nothing else is.
- **A picture is the picture where the terminal can draw one** (kitty graphics, iTerm2, sixel). Anywhere else it is a brightness field like the opening scene, drawn in ink by the renderer in use. `![what it shows](path)` shows a file of the project, at most 20 rows high without its frame, its description dim below it, and it scrolls with the text. It never lies under a card, the box or the list of commands. A file outside the project's folder and its World is named, not drawn, also when a link in the project points to it.
- **A frame shows where a picture ends.** Every picture that is drawn stands in a thin, dim one, from when it begins to be read, so nothing moves when it is there. The box has the only heavy frame and stays the brightest thing. A picture that cannot be shown is a line of words, with no frame.
- **A picture goes with a message as a tag in the box.** Drop a file, press Ctrl+V, or type its path, and `[Image 1: error.png]` stands in the text; Backspace takes it out. What was sent is drawn under the message, at most 8 rows high, from the Ledger: a drawing as the picture made of it, and of one that moves the one frame that went. The upper edge of its frame names it as its tag does, `Image 1`, or by the number alone where that does not fit. Several stand side by side, in their order, and what does not fit beside the others goes on below them. See [Pictures](conversation.md#pictures).
- **A drawing (SVG) is drawn too**, by a process of its own that has 5 seconds and 2 GB and is stopped when it needs more, so a hostile one costs only itself. It gets the text of the drawing: no script runs, and nothing the drawing refers to is read, from disk or from the web. Its words are set in the fonts of the computer. One that has a shape but no size takes the room there is.
- **A picture that moves (GIF, WebP, PNG) moves while it is in sight**, three times at most, and then rests on its first frame, so nothing moves on for ever. It plays again when it comes back into sight or is shown once more. At most two play at once, at ten frames a second, and a long one takes no more memory than a short one. Over ssh, in tmux, in iTerm2, in ink and with `--no-motion` it rests from the start: there a frame costs too much, or motion is not wanted.
- **Nothing is lost on a dark ground.** A picture that can be seen through lies on the background, or on the ink color where dark lines meant for a white page would vanish.
- **What is typed is never lost to it.** The terminal is asked once what it can draw, when the bridge opens. One that does not answer (a tmux nobody looks at) holds the pictures up for two seconds at most; the first screen is there by then, and what was typed meanwhile is in the box.
- **The bridge calls on nobody.** A picture on the web is named and linked, not fetched: an answer must not make the user's machine reach out. One that is missing or cannot be drawn says why in its place.
- **Asking is enough.** "Show me the logo" works: the role `theseus` knows that it can show pictures.

### Connecting a model

- **The box says which models `deep` and `fast` are**, or the one `--model` names, on its lower edge, on every view: dim when all is well, red with the reason in two or three words when one cannot be called.
- **The first model is asked for by its provider**, and takes both jobs. `deep` and `fast` are named only where that model is picked, and `/models` can give each its own afterwards.
- **A provider on this machine is ready only while it answers.** The desk knocks at it every three seconds, on a thread of its own, so the screen never waits.
- **`/models` borrows the box**, and says there what `deep` and `fast` are for. The steps (alias, provider, key or sign-in, model) take the place of the conversation, with the rows to pick from right above the box, and what a step asks for is typed in the box: a filter, a setting, a key shown as dots. `Enter` picks, `Esc` steps back, `Tab` keys a provider anew. `F1` to `F5` leave at once, and `Ctrl+C` and `Ctrl+T` do what they always do.
- **What was half typed waits.** `/models` may stand behind a message, as after one that was refused: the message is in the box again when the flow is over. Right behind a word, `/models` may be the end of a path, so it counts there only while Theseus cannot answer.
- **A pasted key goes into the line that asks for it, or nowhere.** It never reaches the conversation or the Ledger.

## Views

A person who opened Goals and Work could not tell what each tab was for, nor what they could do there. They expected to press a row and see into it, as into a session, and could not. So there is one pattern now, the one people know from everywhere else: a list, `Enter` opens the row, `Esc` goes back to the same place in the list.

| View | What it shows |
|---|---|
| **Chat** (`F1`) | Where the TUI opens: what was said, scrolled with `↑↓`, `PgUp` and `PgDn`. The box under it stays on every view |
| **Work** (`F2`, `F3`) | What needs you first: each Petition and each change to the World a card. Then the goals, with the work on each under it, work that serves no goal of its own under a plain heading, and last the goals nothing was started for. Under a goal stand its day and the sign that it is reached, if it has them. A goal that is over is dim, says "reached" or "dropped", and stands below those that are not. The state of a row stands beside it in words. What Theseus runs for the talk is no work and has no row |
| **History** (`F4`) | One list, by day, the newest last: [Logbook](logbook.md) entries, what work ended, and the changes to the World from git. It is headed by the date on the operator's clock; a watch that goes on over the same date has no second heading. A change names its pages, and the commit is on the page it opens. An entry opens to how it came about, work that ended to its session, a change to what it changed. What happened is told by the names of then, read from git off the UI thread; until they are read, the page's path stands there |
| **Knowledge** (`F5`) | The pages of the World by kind. One opens to its text and to what it goes with, and from there to the next |

- **A view says what it holds** in one plain sentence on top, on a small screen until five pieces of work are done. An empty one says what will stand there and how to begin.
- **Header, page and box are one column**, in the same place whatever stands beside it. What a row holds is on its own page, whole, on every screen size, and never in a pane beside the list. The one thing beside the column, in a wide window, is [what is under way](#what-is-under-way), which is read only. The cursor stays on its row when others move.
- **Opened work reads like the talk.** On top its whole title, its state now, and what it cost. Then what was asked in the user's words and what was agreed, what its crew said, each step in plain words (`read intro.md, b.md`, `changed intro.md +2 -1`, `ran make test: ended with 2`), questions with their answers in place, its parts, and at the end what it does now or what came of it. A step unfolds with `Enter`; a part opens as the work did. In a window of few rows its head and its buttons give way before the last two rows of what it says, so that whatever a pick takes can be read there. It goes on live, and finished work reads the same way. Ids, runs and records are behind "Why".
- **It leads to the talk it came from.** Under its state stands when and with which words it was asked for: `▸ From the talk · 14:02: “Sort my notes by month”`. `↑` from the first row, or the last `→`, goes there, and `Enter` opens the talk at that place, to be read up and down, with a line where the work was offered. It is the same page for an earlier talk, and opens without leaving the one that is open. `Esc` goes back to the work. In the talk, "show me the talk this came from" brings it on a card, and `/talk task/N` opens it. Work that nobody offered in a talk has no such line.
- **What was passed on to its crew** stands there as it stood [on its card](conversation.md#passed-on-from-the-talk): what the user said, and what Theseus added.
- **The page of a proposed change** says who wants it and for which work, and tells its header in sentences. What is unusual there stands out, and what has no words is shown as it is written. Ids and the header itself are behind Why.
- **What holds others up is listed.** Under a plan in Work, a part that was stopped or failed stands above the parts that wait for it, until it is tried again.
- **A card does not name the role**; its Why does.
- **The buttons are the same everywhere**: Start it, Not yet, Stop it, Continue, Try again, Show changes, Why. They stand under the row the cursor is on and at the foot of opened work.
- **The box of opened work talks to its crew**, and says so: "To the crew of “Write the pasta chapter” · it hears this after the step it is on". Under each word stands how far it came: sent, heard at which step, or not heard. Once the work has ended or was stopped, the box says "To Theseus, about “…”", and Theseus answers on the same page, where what it offers can be picked ([Said to a crew at work](conversation.md#said-to-a-crew-at-work)).
- **A result stands where the work ended.** On the page of opened work everything is in the order it happened: what was said before the end is above the result, also a word that came too late for the crew, and what was said since is below it. Work tried again has a page of its own, with its own result.
- **A page reads only what is on screen.** It opens on the newest 120 entries and reads older ones as one scrolls up, so a session of thousands of steps opens as fast as a short one.
- **A result names the files its work changed**, with how many lines came and went; "Show changes" opens the lines. Nothing is said when nothing changed. Only recorded writes are shown as the work's own ([What work changed](harness-engine.md#what-work-changed)).
- **Reading opens whole over the view**, and `Esc` goes back. `/why` tells the story in plain words first, then the records. Changes to the World come from git and are never written into the logbook.
- **Work shows as under way only while a process holds it.** In Work, "Stop it" stands under the row of such work and on its page. "Start it" opens the page of the work first, and a pick there counts once all its words were on the screen.

## What is under way

People saw that something worked and that something waited, but not what: the header had two numbers, and the cards were further up in the talk. So it is told by name, in one place besides the talk, on every view. The width of the window decides where, and one function says it (`Tui::tells` in `ui/status.rs`):

| Where | When |
|---|---|
| **The panel**, in the margin right of the talk | From 156 columns on: the talk stands in the middle, 88 columns wide, and the margin has room for 30 and the gaps. The talk does not move for it |
| **The line** above the box | In a narrower window, or with the panel hidden: while work is open, or its end was not seen. It has a row of its own and covers nothing. The [question before yolo](conversation.md#the-question-before-yolo) comes between it and the box. Not on Work, which tells it all |
| **The header** | Where neither is, as on Work in a narrower window and in one of few rows: how many work and how many need you |

What was spent, a limit that ran out, and records or pages that cannot be read stay in the header always.

- **The panel is read only.** It has no cursor and takes no key. A name picked in the talk puts that work in place of the list: its name, how it stands, what it is at, the user's words it came from and what ran for it. What waits is still counted on top, and `Esc` brings the list back. On top stands what waits: each question with the work that asks under it, and `F3 answer`. An offer is no question, whether it is of work or of words to a crew. Then what failed, in red until it was seen, and the work under way by goal, two rows each: its title and for how long, and what it is at. A heading over it counts how many work and how many wait. Beside what a crew is at the oars row; they rest once nothing was heard of it for long, and what waits has none. Last what ended, dim and under a heading of its own, with the hour or the day. A short window drops what ended first, then what work is at, when the oars go up to the heading, and counts the rest: `4 more · Tab Work`.
- **The line has what presses most**: the oldest question, else a failure and then another end that nobody saw, else the work begun last. Behind it stands how many failed, work and wait, and `F3 answer` where something waits. In a narrow window what waits its turn goes first, then who works, then the title; the question is cut last, and what failed and the key stay.
- **Signs and times are those of Work**: `█` somebody is on it, `▒` it waits, `░` it ended, `✗` it failed, `⚑` it needs you. Time is in whole minutes, `quiet 12 min` once nothing was written for long. There is no step count and no percentage: neither says how much is left.
- **An end is seen** once its entry in the talk was on the screen, or the page of that work was opened. Standing in the panel or in the line is not being seen. Nothing records it: a bridge that opens takes what ended before the user last wrote something as seen, since they had the talk before them, and what ended later as news.
- **It is hidden and shown** by saying so, or with `/panel off` and `/panel on`, for as long as the bridge is open; `panel = false` under `[bridge]` in the user's `config.toml` opens without it. Selecting text in a terminal takes what stands beside it along. With the panel hidden, the line is there at any width.
- **The box says whether to go on talking**: always, for work goes on beside the talk. While a crew is at work its title says how many are, and while a question waits, how many do.
- **The same work may stand in the talk and here.** There it is where it was offered or asks, here it is as it stands now.

## Interaction

- **Petition** (⚑): a request from Theseus for the user's decision, answered in the talk or in Work: `←→` picks and `Enter` decides, and the same presses pick the same answer in both. In Work, `Enter` with nothing picked opens the work that asks. Everywhere in the TUI a Petition waiting on the user reads "needs you".
- **Proposal review**: a change that waits opens on a page of its own: its title and text first, line by line, then its header. While it is read, `↑↓` scrolls it. Approve takes one pick. A rejection, with a reason or without, is shown once more before it is sent, because it is final. Theseus can open a change but never decides one, in any mode. The approval is recorded in the Ledger and as `Approved-by: human` in the commit. If the change says what the user wants (Philosophy, the Vision, a Goal, a rule), the same pick verifies it, as long as the page reads as they were shown ([`Canon.tla`](../../spec/Canon.tla)).
- **Slash commands**: the list is under [Status](#status-build). `/reindex` is planned.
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
- **Three colors.** Background, ink, and the red Thread. On the work screens red means "act now" and nothing else: a Petition, a failure, a broken Thread, a correction. The row under the cursor is raised and bold, so the box stays the brightest thing, and it keeps a red glyph red; only a picked button, a citation or a command is reversed. What is chosen but not under the cursor sits on the palette's surface color, in bold; code sits on it too, plain. A picture the terminal draws itself keeps its own colors: it is evidence, not interface. Each palette also names a raised surface and a dim ink. Tests hold text at a contrast of 4.5:1 and glyphs at 3:1, in 24 bits and in 256 colors. There are five palettes: Aegean (default), Labyrinth, Minotaur, Ariadne (light terminals), and Athena. Each World can pick one.
- **Status uses the same grammar.** █ active · ▒ review or waiting · ░ done · ✗ failed. A settled concept carries no mark, so the eye goes to drafts (▒). Progress and budget bars are drawn with block density too.
- **Motion.** On the opening screen the moonlit ripples, the stars, the oars and the thread move, at no more than 10 frames per second. On the work screens the oars row: beside an answer being given, beside what a crew is doing on its page, in the panel and on a card that is still whole, and beside `N working` where the header has that. The panel had none at first, and people could not tell that work went on. All oars keep one beat, so ten crews cost no more frames than one: four a second. Over the name of work that somebody is on goes a light, up to 120 steps a second (60 in tmux and on battery, 30 over ssh), on its one line in the talk and in the panel. A step of the light alone lays nothing out: only the letters that look different now are sent. Both keep one clock, and how long the light takes follows from the whole name, so the same work moves alike in both places and is seen to be one thing. The light rests where the oars rest, and a name out of sight costs no frames. Work in the line above the box has neither, so a screen with nothing else is still: it is drawn when a minute passes or something happened. At rest nothing is redrawn. A new logbook entry, Petition, or execution status arrives with a brief mark that settles in four steps (`█▓▒░`, about a second); what a key does shows at once. With `ui.motion = false`, still frames are drawn and an arrival keeps a static `•` until it has been seen.
- **Genesis gathers the World.** The ship is Theseus and is there from the start; what comes to be is the user's World, so Genesis draws a globe. Dots stream in from both sides and become a turning globe, each answer sends another stream and lights the land, and the agreement sends rings of light outward before the globe leaves. It never holds anyone up: `Enter` cuts the show short. The globe has only the rows the talk leaves free, and stands still when nothing happens or motion is off. Mock-up: [docs/tui-chat.html](../../docs/tui-chat.html).
- **The screen waits for nothing.** Keys, the engine, and reading the ledger, the World and git each have a thread of their own. The drawing thread asks the engine in rounds and shows the last answers, also about how the ground stands: the folder, the disk, the ledger's file, git. After a refusal it asks for that at once. What a page of work shows is read on a thread of its own too. An answer flows in at one steady speed: a word waits up to a tenth of a second, so that the text does not stop between two lumps from the model.
- **Implementation.** The `theseus-tui::art` module implements the same field function and renderers in Rust and writes directly to a ratatui `Buffer`. `theseus-tui::pictures` reads pictures on a thread of its own and draws them with `ratatui-image`, or through `art`; `theseus-tui::svg` runs this program again as `theseus draw-svg`, which draws with `resvg`; `theseus-tui::film` plays the ones that move; `ui::md` lays out Markdown, once for as long as the text is on screen. Without truecolor it approximates with 256 colors. On a small terminal the ship gives way first; the greeting and the box stay down to 40×12.
