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
- **The sovereign starts work.** An offer is a proposed Task. No crew sails on it, from any command, until the user starts it. "Not yet" is written down, and leaves the offer open.
- **Every answer has a source.** A conversation is a standing Task that serves the Vision, and each answer is a Run of that Task. Budgets, the journal, resumption after a crash and the role's chain of models are the same as for any crew. `theseus why` leads from a crew's effect to its Task, to the answer that offered it, and to the message that was answered.
- **What happened comes back.** The commit that ends offered work also writes its end into the conversation, so a crash cannot separate the two.
- **Work that is stopped comes back as stopped.** It is not told as a failure, and nothing takes it up again by itself. The user may have it tried again, once for each ending: that is a new Task in the same conversation, which the Ledger ties to the one it repeats (`tries`).
- **Work that was cut off waits for a word.** When the bridge opens on work whose process is gone, it says so once and starts nothing. Continue, or `/resume`, goes on with it.
- **Talking a Petition over does not answer it.** The message names the Petition, and the Petition stays open.
- **Nothing said is lost or answered twice.** A message is in the Ledger before anything answers it. Messages are answered one at a time, in order, by one process. What a dead process left is answered the next time the bridge opens or `theseus resume` runs.

## What the model is given

- The World's articles and the role's instructions, as for any crew.
- The earlier messages and answers of this conversation. The newest 240,000 bytes are kept; older ones stay in the Ledger.
- With each message, a brief: what ended or was decided since the last one, which crews are at work, and which Petitions wait.

## Where it is used

| | Say something | Start an offer | Put it off | Stop an answer | Stop work | Go on with work cut off | Try again | Begin again |
|---|---|---|---|---|---|---|---|---|
| Bridge | a plain line | `←→` and `Enter`, or `/start` | the same, or `/later` | `Esc` or `/stop` | `/stop task/N`, `/stop all` | Continue, or `/resume` | Try again, or `/again task/N` | `/new` |
| Command line | `theseus say` | `theseus start task/N` | | `Ctrl+C` | `Ctrl+C`, which only cuts it off | `theseus resume` | | `theseus say --new` |

`/task <goal>` on the bridge still sets a goal without talking first.

A model must be configured for the role. Without one nothing is recorded, and the bridge says what is missing.

## Not built

- A summary of what no longer fits in the window.
- Amending an offer in place. Say what should change, and Theseus offers it again.
- The Genesis conversation, which builds a World rather than working in one.
