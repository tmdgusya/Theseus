# Theseus

Tell Theseus a goal, and it puts AI agents to work on it in your project. It can always tell you why they did what they did.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/opening-light.gif">
  <img src="docs/images/opening-dark.gif" alt="The opening screen. A thread runs from a black-sailed ship down to the box you type in. Theseus says: What shall we work on in cookbook? Ask me anything about this project, or tell me your first goal.">
</picture>

You say what you want, answer three short questions, and agree on one card: who it is for, what gets better, and what to keep to. That card begins your project's **World**, the plain text files in which Theseus keeps what the project is for and what it has learned.

All work starts from there, so all of it can be followed back to why. Any part may be replaced in time, as on the [ship of Theseus](world/philosophy/ship-of-theseus.md), but what was replaced, and the reason, stays on record. And only you decide: what the project is for, and what it knows, changes when you approve it.

[A first session](#a-first-session) · [Install](#install) · [Everyday use](#everyday-use) · [Before you rely on it](#before-you-rely-on-it) · [More](#more)

## A first session

Somebody has a box of their grandmother's recipe cards. They open `theseus` in the folder where they typed them up.

**Say what you want.** Ask it anything first, if you like. When you name a goal, Theseus asks who it is for, what gets better when it is done, and what it must keep to or never do. Pick an answer, or type your own.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/goal-light.png">
  <img src="docs/images/goal-dark.png" alt="The goal, Turn my grandmother's recipe cards into a little cookbook, and under it the second question: What gets better when it is done? Three answers to pick from, or Skip.">
</picture>

**Agree on one card.** Theseus says back what it understood, in your words, and whether each line holds for this goal only or for all work here. If something is off, say what to change. Nothing starts before you pick "Looks right, start".

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/card-light.png">
  <img src="docs/images/card-dark.png" alt="The card, This is what I understood: what gets better, what to keep to, who it is for, and what to work on. The choice Looks right, start is selected.">
</picture>

**Watch it work, and stop it when you like.** Open any piece of work, and it reads like a session: what you asked, what it says and does, what it asks you, what came of it. Talk to the crew while it works. It hears you after the step it is on, and you see when it did. It can look up the talk its work came from, and what you settle there later goes to it when you pick it. "Stop it" stops the work, and what was done stays.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/work-light.png">
  <img src="docs/images/work-dark.png" alt="Under the agreed card, the work is one line that says it is working. A line above the box says what it is doing now, and for how long.">
</picture>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/opened-light.png">
  <img src="docs/images/opened-dark.png" alt="The same work, opened: what was asked and agreed, what it says, and the steps it took. The box below talks to the crew at work on it, which hears this after the step it is on.">
</picture>

**Answer with a pick.** What only you can know, Theseus asks. The work waits, and the question stands in the talk with its answers. You can type about it as long as you like; only a pick decides.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/question-light.png">
  <img src="docs/images/question-dark.png" alt="A question marked in red: Her apple cake says a cup of sugar. Which cup did she mean? The answers are her teacup, a measuring cup, something else, or talk it over.">
</picture>

**See what came of it.** Ask, and the answer shows the pages, pictures and tables of your project.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/answer-light.png">
  <img src="docs/images/answer-dark.png" alt="A picture of an apple cake, and a table with the words of the card beside the measures. Below it, a proposed change named Add Cup waits, with the choice Read it.">
</picture>

**Read a change, then decide.** The answer about the teacup is worth keeping, so the work proposes to add it to the World. You see exactly what would be written, and approve it or turn it down.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/change-light.png">
  <img src="docs/images/change-dark.png" alt="The proposed change in full: a cup on her cards is her teacup, 150 ml. The choices are Why, Approve, Reject, and Say why not. Approve is selected.">
</picture>

**Ask why.** Every piece of work, every answer and every change leads back to what you said at the start.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/why-light.png">
  <img src="docs/images/why-dark.png" alt="The way back from the change: you asked for it, why it matters, what to keep to, who it is for, the question you were asked, your answer, and what the work did.">
</picture>

<sub>These are real screens of a scripted session: the project is made up, and the model's words come from [a script](scripts/pictures.py), not from a model.</sub>

### How much it asks

At first, Theseus offers work, and you start it. Large work may come in parts; once you start it, its parts follow. Say "ask me less", or press `Shift+Tab`, to change that. It starts work without asking only after you picked that yourself:

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/ask-less-light.png">
  <img src="docs/images/ask-less-dark.png" alt="Asked Can you ask me less?, Theseus offers ask, pilot, auto and yolo, each with a sentence on what it does. Switch to yolo is selected.">
</picture>

Even in yolo, it waits for you when work has a question, and before it changes what the project knows or is for.

### Your language, your colours

Write in your own language and Theseus answers in it. Its buttons, hints and messages are in English or Korean, whichever you write in; to choose one yourself, say so, or see [the reference](docs/reference.md#the-bridge).

<img src="docs/images/korean.png" alt="A talk in Korean about the same cookbook, with a table of measures.">

`Ctrl+T` changes the colours. Here is the change to the World again, in another set:

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/change-dark.png">
  <img src="docs/images/change-light.png" alt="The proposed change again, in the other colours.">
</picture>

## Install

You need git, a C compiler, and Rust, by way of [mise](https://mise.jdx.dev) or [rustup](https://rustup.rs). The first build takes a few minutes.

```bash
git clone https://github.com/tmdgusya/Theseus && cd Theseus
./install.sh          # puts theseus into ~/.local/bin; run it again to upgrade
```

It also adds the fonts your computer lacks for what Theseus shows, Korean included, at most 5 MB, into your own font folder. `THESEUS_NO_FONTS=1 ./install.sh` leaves your fonts alone. If you see boxes instead of letters, run `theseus fonts`.

Then open it in a project:

```bash
cd my-project
theseus
```

**Connect a model.** Theseus needs one to think with, from a provider of your choice or on your own computer. Until there is one, the opening screen says so, and `Enter` connects it: find the provider, paste a key or sign in, pick the model. You can say and shape your goal before that, but no work starts. Theseus knows [43 providers](docs/reference.md#models). Yours will charge you as usual; what today has cost stands near the top of the screen, and you can [set a limit](docs/reference.md#spending-limits).

Opening a project writes nothing to it. Your first message starts a record of the talk in `.theseus/`, which git skips, and your first goal writes the World. [The reference](docs/reference.md#your-project-and-its-world) says what goes where.

## Everyday use

Just talk. There are commands, and `/` lists them, but almost all they do you can also ask for in your own words:

- "What is waiting for me?"
- "Stop that."
- "Make the photos bigger, on every page."
- "Why did we decide this?"
- "What has today cost?"
- "From now on, never use more than one exclamation mark."
- "We are done with that goal."
- "Stop dreaming."

What would start or change something comes on a card, and happens when you pick it. A card for work shows your own words and what Theseus adds, and the agents are told exactly that. Change your mind before you start it, and Theseus offers it again; the earlier card closes.

What you say "from now on" can hold for all work to come: pick Always on its card, and every agent is told your sentence as you wrote it.

- **Show it something.** Drop a picture on the terminal, or paste one with `Ctrl+V`.
- **Look around.** `Tab` goes from Chat to Work, your goals and what is done for each; History, what happened and why; and Knowledge, what the project knows. `Enter` opens what is selected, `Esc` goes back.
- **See what changed.** Work that is done names the files it changed, and "Show changes" shows them line by line.
- **Close it when you like.** Work under way waits, and goes on when you open Theseus there again.

## Before you rely on it

- **There is no sandbox.** Work runs commands and writes files with your rights, and does not ask before each one. That reaches Theseus's own records too: your rules are safe from a page or a commit an agent writes, not from one that sets out to forge the records. Keep the project in git, and give Theseus no access that you would not give a new colleague.
- **On Linux you can shield Theseus's own things.** Say "shield the crews", and from then on the commands of work cannot change Theseus's records, settings or program, nor read your sign-ins. It is off until you turn it on. The rest of your computer stays as open as before, and a program made to break out still finds a way. [What it keeps, and what not](docs/reference.md#the-shield).
- **It dreams.** While it is open and you are away, it goes over past work with the model and leaves you a report. Nothing limits what that costs unless you [set a daily limit](docs/reference.md#spending-limits); then it may use a tenth of it. "Stop dreaming" ends it.
- **Not built yet.** Theseus does not look for new goals by itself; you say what comes next. Nobody but you reviews what it wants to add to the World. Its agents have no web search of their own. The [full list](docs/development.md#not-built-yet) is longer.

## More

- [Reference](docs/reference.md): models, limits, fonts, the screen in detail, every command.
- [Development](docs/development.md): how it works inside, building, testing, what is not built yet.
- [Why it is made this way](world/philosophy/charter.md): the ship, [the thread](world/philosophy/ariadnes-thread.md) and [the blueprint](world/philosophy/daedalus-blueprint.md).
- [`world/`](world/index.md): the design of Theseus itself, kept in a World like the one it makes for you.
