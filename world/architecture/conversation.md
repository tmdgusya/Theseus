---
type: Design
title: Conversation
description: How the user talks with Theseus, and how talk becomes work without losing the Thread.
status: draft
tags: [conversation, tui, ledger]
generated: {by: "claude-code/opus-5.6", at: "2026-12-25T00:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: depends_on, to: tui.md}
    - {rel: depends_on, to: crew-swarm.md}
---

# Conversation

The user talks with Theseus in plain words. Theseus answers, looks things up, and offers work. The user decides which work starts. The protocol is [`spec/Conversation.tla`](../../spec/Conversation.tla), written before the code.

## Rules

- **Talk is not work.** Theseus answers in the built-in role `theseus`. It reads files and the Canon, and its one effect is `thread.propose`. A World may change its instructions and its model in `crew/theseus.md`, but a grant of `sh`, `fs.write`, `fs.edit`, `memo.set` or `petition.ask` is refused.
- **The sovereign starts work.** An offer is a proposed Task. No crew sails on it, from any command, until the user starts it or has a standing order in force that starts it ([below](#how-much-theseus-does-by-itself)). "Not yet" is written down, and leaves the offer open.
- **Every answer has a source.** A conversation is a standing Task that serves the Vision, and each answer is a Run of that Task. Budgets, the journal, resumption after a crash and the role's chain of models are the same as for any crew. `theseus why` leads from a crew's effect to its Task, to the answer that offered it, and to the message that was answered.
- **What happened comes back.** The commit that ends offered work also writes its end into the conversation, so a crash cannot separate the two.
- **Talking a Petition over does not answer it.** The message names the Petition, and the Petition stays open.
- **Nothing said is lost or answered twice.** A message is in the Ledger before anything answers it. Messages are answered one at a time, in order, by one process. What a dead process left is answered the next time the bridge opens or `theseus resume` runs.

## How much Theseus does by itself

The bridge has four modes. The name of the one in force is always beside the box, in a colour of its own. `Shift+Tab` goes to the next, `/autonomy <mode>` to the one named, and `/autonomy` says what each does.

| Mode | Level | Work offered in the talk | Ready Tasks | Colour |
|---|---|---|---|---|
| `ask` | L0 | waits for the user | go out on `/dispatch`, each after a question | teal |
| `pilot` (default) | L1 | waits for the user | go out on `/dispatch`; those outside a Voyage after a question | plain ink |
| `auto` | L2 | waits for the user | go out on `/dispatch` | amber, blue where the thread is bronze or gold |
| `yolo` | L2 | starts by itself | go out by themselves | magenta, the whole box |

- **A mode is the sovereign's act.** Only a key or a command on the bridge changes it. The next decision is made under it, also when crews are at sea. Theseus cannot change it, and no choice it offers can.
- **Yolo is a standing order.** It covers what is offered while it is in force. Earlier offers, and those put off, keep waiting. Leaving yolo ends the order at once; work already started goes on. Ready Tasks go out once yolo has stood for two seconds, so passing it with `Shift+Tab` sends nobody.
- **Yolo starts Tasks and nothing else.** It answers no Petition, agrees to no first goal, approves no change to the Philosophy or the keel, and lifts no budget. How the hull changes is a separate setting, `/improve`.
- **A mode lasts for one session.** The bridge opens as `--autonomy` says, else as `autonomy` under `[bridge]` in the user's own `~/.config/theseus/config.toml` says, else in `pilot`. So yolo comes back only where the user asked for that.
- **A project may ask for less, never for more.** The same key in the project's `.theseus/config.toml` counts only when it makes Theseus ask more than the user's level does. A crew can write that file, and a cloned repository can bring one. A higher mode there is ignored, and the bridge says so once when it opens, with the file and how to choose the mode oneself. A file named with `--config`, and the one beside a ledger named with `--db`, count as the project's. `theseus dispatch` and `theseus watch` do not read the key: their level is their `--autonomy` option.
- **What this does not stop.** A crew runs with the user's own permissions. One that may write files or run commands can also change `~/.config/theseus/config.toml`, and the next session would open in the mode it wrote. That session shows the mode beside the box, and its first entry in `mode_changes` names the file the mode came from.
- **Every change is recorded** in `mode_changes`, append-only: from, to, who, how and when. A start or a dispatch under yolo names its order, the Ledger refuses one whose order is over, and `theseus why` leads from the work to the order. Looking at the mode does not create a Ledger: a change made before there is one is written with the first message.

The `Guarded` tool policy is not tied to `ask`. It asks about every edit and every command, builds and tests included, a script can call its own command idempotent and pass, and `theseus resume` would take the same run up without it. `ask` therefore gates which work goes out, not each step a crew takes.

[`spec/StandingOrder.tla`](../../spec/StandingOrder.tla) checks the modes with `EveryStartCovered` and `ModeOnlyBySovereign`, and [`spec/DispatchLevels.tla`](../../spec/DispatchLevels.tla) a level that changes under way.

## What the model is given

- The World's articles and the role's instructions, as for any crew.
- The earlier messages and answers of this conversation. The newest 240,000 bytes are kept; older ones stay in the Ledger.
- With each message, a brief: what ended or was decided since the last one, which crews are at work, and which Petitions wait.

## Where it is used

| | Say something | Start an offer | Put it off | Stop an answer | Begin again |
|---|---|---|---|---|---|
| Bridge | a plain line | `←→` and `Enter`, or `/start` | the same, or `/later` | `Esc` or `/stop` | `/new` |
| Command line | `theseus say` | `theseus start task/N` | | `Ctrl+C` | `theseus say --new` |

`/task <goal>` on the bridge still sets a goal without talking first.

A model must be configured for the role. Without one nothing is recorded, and the bridge says what is missing.

## Not built

- A summary of what no longer fits in the window.
- Amending an offer in place. Say what should change, and Theseus offers it again.
- The Genesis conversation, which builds a World rather than working in one.
