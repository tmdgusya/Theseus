---
type: Decision
title: Each project folder has its own World
description: Theseus finds the project it is opened in and uses the World inside it. The World is committed with the project, the Ledger stays beside it, and nothing is written before the user states a goal.
status: draft
tags: [world, genesis, ledger, tui]
generated: {by: "claude-code/opus-5.6", at: "2026-12-25T03:00:00Z"}
theseus:
  rationale: >
    A Vision and its Principles belong to one project. With one World per user, the goals of a second project
    serve the Vision of the first, and the Thread leads to the wrong intent.
  alternatives:
    - One World per user (the build today) — a second project inherits the first one's Vision
    - A World per project kept in the home directory — keeps the project's git history clean, but the World is not shared with the team, does not follow the code, and is lost when the folder moves
    - A World in `.theseus/`, outside the project's git — same losses, and `git clean -x` deletes it
  relations:
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/charter.md}
---

# Each project folder has its own World

The user decided on 2026-12-25 that each project folder has one World. This is what [World bundle structure](../ontology/world-bundle.md) already says, and it settles Q2 in [Open Questions](../open-questions.md). The rest of this page is a proposal. Nothing here is built. Picture: [docs/worlds.html](../../docs/worlds.html).

## Which project is it

The first rule that matches wins.

1. `--world` or `--db` is given: use it, as today.
2. The folder, or one above it, holds a World: use the nearest. The search stops at the top of the git repository, or below the home directory when there is no repository. A World is a `world/world.md` whose type is `World`. A folder that is only named `world/` is not one.
3. The folder is in a git repository: the project is the top of the repository, and its World is blank.
4. The folder is the home directory or `/`: use the personal World in `~/.local/share/theseus`, as today.
5. Otherwise the folder itself is the project, and its World is blank.

The opening screen names the project, so a wrong guess shows before anything is said. Theseus works from the top of the project, whichever subfolder it was opened in. A part of a monorepo gets a World of its own with `--world`, and rule 2 finds it from then on.

## What is written, and when

| Moment | Written |
|---|---|
| Theseus opens | Nothing |
| The first goal is stated | `.theseus/` with the Ledger, and a `.gitignore` in it that ignores the folder itself. The project's own `.gitignore` is not touched |
| The user agrees to the card | `world/`, committed to the project's current branch. A commit holds only World files; whatever the user has staged stays staged |

- Outside git, `world/` becomes a repository of its own. The project folder does not.
- If `world/` is taken by something else, the World goes to `theseus-world/`, and rule 2 looks there too.
- If git ignores that path, or a commit hook refuses, Theseus says so and `/genesis` tries again. It does not bypass the project's hooks.

## Blank, absent or present

The World follows the branch, but the Ledger does not. So a missing `world.md` has two meanings.

| `world.md` | Genesis in the Ledger | Meaning |
|---|---|---|
| no | not finished | **Blank.** The next goal opens the questions, or they go on where they stopped |
| no | finished | **Absent.** This branch does not have the World. Theseus names a branch that does and asks nothing again |
| yes | any | **Present.** Use it. After a fresh clone the World is there and the history starts empty |

A World that appears during the questions was made by a hand or by a teammate. It stands, as `HandIsKept` in [Genesis.tla](../../spec/Genesis.tla) already demands.

## What stays with the user

- The model catalog and credentials stay in the user's configuration. A new project must not ask for them again.
- Budgets need a user default. The configuration is beside the Ledger today, so a new project would start with no cap. `~/.config/theseus/config.toml` gives the defaults and the project's own file overrides them.

## Limits

- Each git worktree has its own Ledger, so Tasks and logbooks are not shared between worktrees. The World is shared through git.
- A daily cap counts one project. Two projects open at once can each spend it.
- Each open project dreams for itself.
- A Principle learned in one project does not reach another. That is Q4, a personal Philosophy that Worlds extend.

## Order of work

1. `spec/Genesis.tla`: the World is created rather than updated, and a branch switch can take it away and bring it back. New properties: opening writes nothing, and a finished Genesis never asks again.
2. Finding the project, and starting without a Ledger.
3. Genesis without a starter page.
4. The user's default configuration.

A personal World that is already in the home directory stays as it is. Nothing is moved.
