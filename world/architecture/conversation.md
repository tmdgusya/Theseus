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

The user talks with Theseus in plain words. Theseus answers, looks things up, and offers work. The user decides which work starts. The protocol is [`spec/Conversation.tla`](../../spec/Conversation.tla), and [`spec/ConversationActs.tla`](../../spec/ConversationActs.tla) for what the bridge itself can do. Both were written before the code. [`spec/ConversationAnswers.tla`](../../spec/ConversationAnswers.tla) adds the words typed while a question waits, [`spec/Briefing.tla`](../../spec/Briefing.tla) is about [what was agreed](#what-was-agreed), and [`spec/Pictures.tla`](../../spec/Pictures.tla) about [pictures](#pictures). [`spec/GenesisTalk.tla`](../../spec/GenesisTalk.tla) puts the talk around the [first goal](#before-there-is-a-world).

## Rules

- **Talk is not work.** Theseus answers in the built-in role `theseus`. It reads files and the Canon, and all it can do is offer: a Task with `thread.propose`, or something the bridge does with `bridge.offer`. A World may change its instructions and its model in `crew/theseus.md`, but a grant of `sh`, `fs.write`, `fs.edit`, `memo.set` or `petition.ask` is refused.
- **The sovereign starts work.** An offer is a proposed Task. No crew sails on it, from any command, until the user starts it or has a standing order in force that starts it ([below](#how-much-theseus-does-by-itself)). "Not yet" is written down, and leaves the offer open.
- **Typing never decides.** A card decides, and only when the user picks a button on it. "Yes, do it" is a message like any other, so the card of the work that the answer before offered comes back just above the box, once, and Theseus says which button to pick. A card nobody picked does not follow the talk around: it stays where it was offered, and Work lists it with the same buttons.
- **An `Enter` out of habit picks nothing.** After a message is sent nothing is lit. After a "yes" a button is, so for half a second it takes no `Enter`: whoever ends a line with two has not read yet what the second would do.
- **The sovereign stops work.** A stop ends one Task that is under way, with what it was split into and the commands it runs, and leaves the others at work. It is written in the Ledger before anything acts on it, so it reaches a crew in another process and holds after a crash. It is final: no crew takes the Task up again. What the Task had done stays, and the conversation is told that it was stopped.
- **Every answer has a source.** A conversation is a standing Task that serves the Vision, and each answer is a Run of that Task. Budgets, the journal, resumption after a crash and the role's chain of models are the same as for any crew. `theseus why` leads from a crew's effect to its Task, to the answer that offered it, and to the message that was answered.
- **What happened comes back.** The commit that ends offered work also writes its end into the conversation, so a crash cannot separate the two.
- **Work that is stopped comes back as stopped.** It is not told as a failure, and nothing takes it up again by itself, not under a standing order either. The user may have it tried again, once for each ending: that is a new Task in the same conversation, which the Ledger ties to the one it repeats (`tries`).
- **Work that was cut off goes on.** When the bridge opens on work whose process is gone, that work goes on from where it stopped, in every mode, and a line says which. The user's word for it was given when it started. It waits only while no model it may use can be called, or when going on failed; then its card says why, and Continue or `/resume` tries again.
- **Talking a Petition over does not answer it.** The message names the Petition, and the Petition stays open. A change to the World that waits is talked over in the same way: Theseus is shown it line by line, and it stays open.
- **A change to the World is decided where it can be read.** Theseus opens it when asked, and never offers to approve or reject it on a card. The first choice there only shows why it was proposed.
- **A question is answered where the user talks.** A Petition that waits is a card in the talk: the question, the work it belongs to, and what can be picked. The asker may give two to six `options`; "Something else…" and "Talk it over" are always there. The card is read from the Ledger, so it is there again when the bridge opens again. A card offers and never picks.
- **Typing never answers a question. Picking does.** Words that look like an answer come back as a card, `Answer "8"?`, with "Answer with this" and "Just talking". When the words are none of the choices of the question, the card says so. Nothing is sent until one is picked. An answer written after "Something else…" comes back the same way.
- **A yes or no is picked, never read out of words.** Some questions are asked by a program that waits for `approve` or `reject`: before a crew changes what the project is for, before a Task goes out, before the hull changes. Words typed there, in any language, come back with "Approve", "Reject", and "Reject, and say this". They only go along with the pick: the crew gets them beside the verdict, and they stay on record. The Ledger refuses anything else as the answer, also from `/answer` and `theseus answer`.
- **Nothing said is lost or answered twice.** A message is in the Ledger before anything answers it. Messages are answered one at a time, in order, by one process. What a dead process left is answered the next time the bridge opens or `theseus resume` runs.
- **Work goes on by itself.** Work that a dead or closed process left in the middle goes on from its journal the next time the bridge opens, and the bridge says so. Nobody has to ask twice. One crew is at a Task at a time, also across processes. When none of its models can be called, it waits until one is connected.

## How much Theseus does by itself

The bridge has four modes. The name of the one in force is always beside the box, in a colour of its own. `Shift+Tab` goes to the next and [asks before `yolo`](#the-question-before-yolo), `/autonomy <mode>` goes to the one named, and `/autonomy` says what each does.

| Mode | Level | Work offered in the talk | [Parts](#parts-of-started-work) of started work | Other ready Tasks | Colour |
|---|---|---|---|---|---|
| `ask` | L0 | waits for the user | wait for the user | go out on `/dispatch`, each after a question | teal |
| `pilot` (default) | L1 | waits for the user | start as far as the card said so | go out on `/dispatch`; those outside a Voyage after a question | plain ink |
| `auto` | L2 | waits for the user | start as far as the card said so | go out on `/dispatch` | amber, blue where the thread is bronze or gold |
| `yolo` | L2 | starts by itself | start by themselves | go out by themselves | magenta, the whole box |

- **A mode is the sovereign's act.** Only a key or a command on the bridge changes it. The next decision is made under it, also when crews are at sea. Theseus may offer a change on a card, and only the user's pick makes it. The card for `yolo` says what goes unasked, what does not, and how to leave.
- **Yolo is a standing order.** It covers what is offered while it is in force. Earlier offers, and those put off, keep waiting. So does an offer that brings back work the user stopped: one in answer to a message about that work, also a word its crew did not hear any more, one with its title, and one that takes the place of such an offer (`StoppedNeedsAPick`). Leaving yolo ends the order at once; work already started goes on. `/stop all` leaves yolo for `pilot`, or the next work Theseus offers would start. Ready Tasks go out once yolo has stood for two seconds, so whoever takes it back at once has sent nobody. At most `--max` crews are out at once, those for offers and for ready Tasks together; the rest wait undecided and stay so if yolo is left.
- **Yolo starts Tasks and nothing else.** It picks nothing on a card of `bridge.offer`, answers no Petition, agrees to no first goal, approves no change to the Philosophy or the keel, and lifts no budget. How the hull changes is a separate setting, `/improve`.
- **A mode lasts for one session.** The bridge opens as `--autonomy` says, else as `autonomy` under `[bridge]` in the user's own `~/.config/theseus/config.toml` says, else in `pilot`. So yolo comes back only where the user asked for that.
- **A project may ask for less, never for more.** The same key in the project's `.theseus/config.toml` counts only when it makes Theseus ask more than the user's level does. A crew can write that file, and a cloned repository can bring one. A higher mode there is ignored, and the bridge says so once when it opens, with the file and how to choose the mode oneself. A file named with `--config`, and the one beside a ledger named with `--db`, count as the project's. `theseus dispatch` and `theseus watch` do not read the key: their level is their `--autonomy` option.
- **What this does not stop.** A crew runs with the user's own permissions. One that may write files or run commands can also change `~/.config/theseus/config.toml`, and the next session would open in the mode it wrote. That session shows the mode beside the box, and its first entry in `mode_changes` names the file the mode came from. In the same way, `theseus` refuses to decide for the user when a script's `sh` runs it: approve, reject, answer, start, any run, a dream order, a sign-in, a seal, or the bridge itself, in yolo or not. It knows by a variable that `sh` sets, which a script bent on it can take away. So this stops accidents and plain attempts, and there is no sandbox behind it. On Linux the user can turn on [a shield](../decisions/2026-12-26-shield-for-crews.md) (`/shield on`, or by saying so and picking): then a crew's command can change neither that file nor the Ledger. Like a mode, only the user's own act turns it on or off; unlike one, it stays for the sessions after. Commands that only read, and `theseus exec`, work there as anywhere.
- **Every change is recorded** in `mode_changes`, append-only: from, to, who, how and when. A start or a dispatch under yolo names its order, the Ledger refuses one whose order is over, and `theseus why` leads from the work to the order. Looking at the mode does not create a Ledger: a change made before there is one is written with the first message.

The `Guarded` tool policy is not tied to `ask`. It asks about every edit and every command, builds and tests included, a script can call its own command idempotent and pass, and `theseus resume` would take the same run up without it. `ask` therefore gates which work goes out, not each step a crew takes.

[`spec/StandingOrder.tla`](../../spec/StandingOrder.tla) checks the modes with `EveryStartCovered` and `ModeOnlyBySovereign`, and [`spec/DispatchLevels.tla`](../../spec/DispatchLevels.tla) a level that changes under way.

### The question before yolo

`Shift+Tab` goes round the modes at once, but yolo starts work by itself. So there the key only asks. Above the box, on every view, stands what the card for `yolo` says: what goes unasked, what does not, and how to leave.

- **Only a pick enters yolo**: "Switch to yolo", lit with an arrow, then `Enter`. An `Enter` counts only once the question could be read, and a second one sends nothing out of the box.
- **It is asked every time**, not only the first. `Shift+Tab` again goes on to `ask`, so the way round never ends there. `Esc` and "Not now" leave the mode as it was.
- **What is in the box stays.** Whoever types goes on with that, and the question goes away. A "yes" typed into the empty box is an answer to it, though: the question is back with its button lit, and `Enter` picks it.
- **Who names yolo is not asked again**: `/autonomy yolo`, `--autonomy yolo`, the user's own configuration, or the card Theseus offers when they ask for it in the talk.

[`spec/BeforeYolo.tla`](../../spec/BeforeYolo.tla) checks this with `NoKeyEntersYolo`, `OnlyByAPick`, `NeverStuck` and `DraftStays`.

## Which words come back

While a question waits, a typed line is held in these cases:

| The line | What happens |
|---|---|
| One of the options, whatever its case, quotes or last `.` or `!` | Always comes back. |
| Any other words | Come back once for each question. After that they are talk, and the bridge says that the question still waits. |
| Ends in `?`, or is a command | Never comes back. |
| "yes" or "do it" while another card offers something too, such as work to start | Goes to the talk. It may be meant for that card, and Theseus says which button to pick. |
| "yes", "do it" or "좋아" right under the card of the newest answer, and no question waits | Lights the first button of that card. `Enter` picks it, `Esc` leaves it. Nothing is sent or decided; said once more, it goes to the talk. |
| The same while a question waits that takes only `approve` or `reject`, and nothing else is on offer | It comes back on the card with "Approve" lit. `Enter` picks it, `Esc` leaves it. |

An option typed in full is almost never small talk, so asking each time costs little. Other words may be an answer or may not, so one card is enough to show how answers are given. Typing on past the card means "Just talking": the held words are sent first, in the order they were said.

## Everything the bridge does can be asked for

A user who says "stop dreaming" or "show me what happened" must not be sent to a command. Theseus calls `bridge.offer({ do, with? })`, and a card appears under its answer: what will happen, what to know first, and a button that names the act beside "Not now".

- **A closed table.** What can be offered is `ACTIONS` in `crates/theseus-host/src/bridge.rs`: a name, the command line it stands for, the words on the card, and what its argument must be. The model writes a name from the table, never a command. The host checks that what the argument names exists. The types the model sees are generated from the table, so one entry adds a command.
- **A goal lives by the same cards.** "This week, let us get the tables right" gives a card that sets a goal for the next days (a Voyage), with a day and a way to tell that it is reached if the user gave them. A longer aim is an Epoch. "That is done" and "let us drop it" give cards too, and an ended goal can be taken up again. Its page stays, with `state: done` or `abandoned`, and each step is a commit in the user's name. No new work can serve an ended goal, none goes out for it by itself, and work under way goes on ([`spec/Goals.tla`](../../spec/Goals.tla)). By hand it is `/goal <words> | soon | by 2027-01-31 | done when <words>`, and `/goal done|drop|reopen goals/x.md`. A goal that an older build dropped by retiring its page counts as dropped, and is set anew instead of taken up.
- **Only the role that talks has it.** A World cannot grant `bridge.offer` to a crew role, and `grant: all` does not include it.
- **No setting runs an offer.** The bridge carries one out only when the user picks it, whatever the autonomy. Otherwise a model could raise its own autonomy, or approve its own change. The cards are in tables of their own, which nothing that starts Tasks reads.
- **On record first, and once.** The choice is in the Ledger before anything is done. The bridge then does what typing the command would do, and records what came of it. If the process dies in between, the card says that nobody knows how it went, and nothing is done again.
- **Only what still makes sense.** An option that is so already, or whose Task is over, loses its button and says why. One pick closes a card, so starting, stopping or trying again two pieces of work takes a card for each. A later answer that offers something else takes the place of the cards before it. "Not now" closes a card; ask again to get a new one.
- **Looking needs no choice.** Opening a view or the reason behind something changes nothing in the World, the Ledger or the way the ship runs, so there is nothing to decide, and asking twice for it would be a confirmation dialog. It opens when the answer has ended, only if the user is still in the conversation with nothing typed or picked, and `Esc` goes back. Otherwise it waits as a button.

A limit for a day, in dollars, is set the same way. It holds until `[budget]` in `config.toml` changes: whichever changed last holds, and `/budget` says which. "Use another model" opens `/models`.

`theseus why offer/N` leads from a card to the answer that offered it and the message that asked, and says what was chosen and what came of it.

An earlier conversation is never lost: `/back`, or asking for it, goes back to it. Work put off there can be started from any conversation.

## The language of the bridge

What the bridge itself says, its buttons, hints, notices and errors, is in English or Korean. The person sets nothing up for that.

- **It follows what they write.** Before they wrote anything, the locale tells it. After that their own messages do, also those of the last time. What they picked, an example among them, is not their writing.
- **One message proves little.** Only what reads as a sentence counts: a command, a file name, code, the output of a program, a quote or "ok" tells nothing. The first sentence decides, and after that it takes two in a row to change, so a pasted error does not turn the buttons.
- **What they choose wins, and lasts.** "Show the buttons in Korean" gives a card like any other setting, `/language ko` does the same, and both write `language` under `[bridge]` in their own configuration. A project's file has no say: which language somebody reads is nothing a repository knows.
- **A card does not change under a pick.** The language changes for the whole screen at once, only when they write or choose, and then nothing is lit and no `Enter` counts until the new words were on the screen ([`Nod`](../../spec/ConversationActs.tla) and the rule about cards that are read first hold as before).
- **A name has no translation.** Views, commands, modes, settings, roles and the pages of the World are called the same in both, so that what one person writes down another finds.
- **The Ledger keeps what was on a button in every language**, beside the act it stands for, so an old card reads in the language of whoever looks at it now. A card from before there were languages stands as it was written.
- **The model is told the language of the buttons** while it is not English, for it says which one to pick. What it is told as instructions, what goes into the Ledger for the engine, and the command line stay English.

## Before there is a World

A person who opens Theseus in a project asks what it does before they trust it with a goal. With a model connected, that gets a real answer.

- **Theseus reads, and that is all.** It has `fs.read`, `fs.list` and `budget.remaining`. It writes nothing, runs no command and offers no Task, since a Task serves a World. No page lying in the project gives it more; a `crew/theseus.md` there may still choose the model.
- **Opening writes nothing. The first message makes the Ledger.** Every model call is recorded and counts against the budget, so there must be a Ledger before there is a call. It is `.theseus/ledger.sqlite`, in a folder with a `.gitignore` of its own, so `git status` stays clean. The bridge says so above the talk. When no model can answer, nothing is made.
- **What is a goal is asked, not guessed.** A line that asks something, with or without a question mark, that only greets, or that has a picture, goes to Theseus. Any other first line comes back with "Is this your first goal?". "No, just talking" sends it to Theseus, and from then on every line is talk.
- **It is asked once.** Whoever types on instead of picking gets an answer to all they said. What may be a goal among it stays below the answer as "Start with …", which `Esc` leaves, and which gives way to a card of Theseus.
- **An answer sent before its question shows is not lost.** It waits under the question, lit, and one more `Enter` makes it the answer.
- **The first goal lives in Chat.** A line about it that is typed on Work, History or Knowledge opens Chat. An answer from there waits under its question in the same way, as the question was not on screen. A question that comes meanwhile marks the tab of Chat.
- **A goal may come out of the talk.** To "do that", Theseus puts the goal on a card in one line (`goal.first`, which stands for `/genesis <goal>`). Only the pick begins it, and then come the questions. `/why` on the first work leads back to that card and to the message before it.
- **A question may be asked at any point.** Asked while a question of the first goal or its card is open, it is answered above it. Theseus is told where the goal stands, and nothing is decided.
- **It is one talk.** The conversation from before is the one the first Task belongs to. After the agreement the talk goes on in it with all that was said, now with the World.
- **The card says what an agreement writes**: how many pages, in which folder, and where they are committed. Files that are somebody else's are never written over or committed: a project with its own `world/` gets `theseus-world/`, and where neither can be used the goal is refused before its questions.

Without a model nothing of this is there: the bridge says how to connect one, and the questions of a first goal can be answered.

## What was agreed

A crew is told the title of its work and a brief, `thread.propose({ title, brief: { said, added } })`, and holds to them. The talk itself it [can read](#the-talk-behind-the-work), but nothing there is an order.

- **`said` is the user's own words.** The host looks each quote up in what the user said in this conversation, [without the pages they pasted](#what-holds-from-now-on). It has to stand there, spaces, case and punctuation aside. A small slip of spelling in a longer word does not matter ("instead" for the "insted" they typed) when only one passage can be meant. What turns a sentence round never passes for a slip: a number, a "not", an opposite, a Korean ending. Otherwise the offer is refused, and the refusal gives the nearest sentence the user did say. The Ledger keeps the words as the user typed them, and the message they are from.
- **A quote brings its whole sentence.** "push to main" may stand in "Never push to main", and in Korean the turn comes at the end. So the card and the crew always get the sentence, once however many quotes are from it. It ends at a full stop or a "!" with a space after it, or at an empty line. A line break by itself ends nothing, because many people break lines and never type a stop. A question goes on to its answer, and what has a colon in it to the end of its paragraph. A list is never taken apart: "Never do these:" may stand above it, over an item with others below it, or after it, so the whole list comes with the lines before and after it. Too much of what they said misleads nobody. Too long a brief is refused, never cut. Whether the sentence beside it belongs to it ("Only on Fridays. Push to main.") nobody can know: the card shows what the crew will be told.
- **Changed work is offered anew, and the earlier card closes.** `thread.propose({ …, replaces: 'task/N' })` names the offer it changes. The commit that makes the new one closes the old one, whose card then says "replaced by the card below". Nothing starts it any more: no button, no command, no yolo, no pick made on a screen drawn before. What came after the old one comes after the new one. A model may forget the name, so an offer with the same title in the same talk closes the older one by itself. Titles that are only near stay open, both of them, and the model is told so. Closing the wrong one would lose work without a word; an open card starts nothing by itself. Work that has started is not replaced, nor offered a second time under the same title: Theseus offers to stop it first.
- **Each crew is told which part is its own.** One message may ask for three things. Every crew hears the whole of what was quoted, then "Your part of that", and that the rest is for others.
- **`added` is what no sentence of theirs says**: what the two concluded together, what Theseus promised, what their words point at. The card shows the two apart, before Start. The brief is to carry the direction and what the result will be judged by, from anywhere in the talk, and not only the tasks. Ideas that were dropped stay out.
- **What the card shows is what the crew is told**, in every run: after a crash, on another model, and when the work is tried again. The lines are in `brief_lines`, append-only. Saying more changes no offer; Theseus offers the work [anew](#what-was-agreed).
- **Parts inherit it.** Work that a crew splits off has the brief of the whole. The crew may add to it, and that is told as the crew's. It quotes nobody: it was not in the talk.
- **One briefing, in one order**, from `crates/theseus-crew/src/briefing.rs`: the title, what the user said, what Theseus added, what a planning crew added, [the rules the user keeps](#what-holds-from-now-on), what the user decided about the project (the Vision, who it is for, the principles), the Thread, the work before this. What nobody has decided yet is left out. A brief holds at most 6,000 characters and is never cut; a longer one is refused when it is offered. The refusal says how much to take out, which line is the longest and what to keep, and that the crew can read the rest in the talk. The other parts have limits, and say so where they are cut.

Work ordered outright (`/task`, a first goal) and offers from before version 14 of the Ledger have no brief.

## The talk behind the work

A brief says what was agreed, not how it came to that. So a crew can look the talk up with `thread.talk({ before, after, limit, search })` ([`spec/TalkBehind.tla`](../../spec/TalkBehind.tla)). It changes nothing.

- **The talk the work was offered in, and no other.** A part, and work tried again or gone on with after a limit, reaches the talk of its whole or of its first try. There is no way to name another talk or another project. Work that nobody offered in a talk (`theseus run`, `/task`, a first goal) is told that there is none to read.
- **Who said what, in order.** Each entry is a message and what Theseus answered to it. A page holds 20 of them unless the crew asks for another number, up to 100, and about 40,000 characters. It ends with the message that led to the offer; `before` and `after` read on from there, and `earlier` and `further` say how much is left. What was said after the offer is marked `later`. `search` finds the messages with all of the given words.
- **Background, never an order.** Its briefing says in two sentences that the talk is there and when to read it: when the direction, the taste or what counts as good is not clear from the brief. Nothing of the talk is copied there. Each page comes with a reminder that the brief is what holds and that an idea may have been dropped. What was pasted into the talk stands apart, as data.
- **Every crew has it**, whatever its role grants, as it has `thread.task` and `report`. Only the role that talks with the user has not: it is in the talk.
- **On record like every call.** A run that is taken up after a crash sees the page it saw before, also when the talk went on meanwhile.

## Said to a crew at work

Whoever opens a piece of work and types into its box speaks to its crew ([`spec/Words.tla`](../../spec/Words.tla)).

- **The box says who hears it.** "To the crew of “Write a tune” · it hears this after the step it is on", while a crew is or will be at it. Once it has ended or was stopped: "To Theseus, about “Write a tune”". A question goes to the crew as well: it knows why it did something, and it is told to answer first, in a sentence or two, and then to go on.
- **A word is on record first, then heard.** The crew hears it between two steps, never in the middle of a command. Under the word stands how far it came: "sent", "heard at step 4", or "not heard: it had finished". `/why word/N` tells who said it to what, who heard it, and what that crew said and did next.
- **It holds from then on**, like what was agreed: for every later run of that work, for its parts, and when the work is tried again. It goes before what was agreed earlier where the two differ.
- **It comes too late only when there is no more step.** A crew cannot report while a word waits: it hears it first. When the work was stopped or broke off before the crew said anything to it, Theseus gets the word in the commit that ends the work, and answers without being asked again: with another try, which is told the word too, or with new work. Where nobody ever talked with Theseus, as after `theseus run`, the word waits, and is the first thing in the first talk.
- **It decides nothing.** It approves nothing, starts and stops nothing, and lets the crew do nothing it could not do before. While the crew waits for an answer, words that may be that answer come back first with "Answer with this" and "Just talking". What is just talk is heard once the question has its answer.
- **It can be asked for in the talk**, and what was asked for goes on [a card](#passed-on-from-the-talk). `/tell task/N <words>` and `theseus tell task/N "<words>"` say something to it at once. What was pasted is told to the crew as pasted: to be read, asking for nothing by itself.
- A picture goes to Theseus, not to the crew. One word holds at most 6,000 characters, and all words to one piece of work 24,000; more is refused, never cut.

### Passed on from the talk

What the talk settles later can concern work that is under way. Theseus offers by itself to pass it on ([`spec/PassedOn.tla`](../../spec/PassedOn.tla)): "Tell the crew of “Write a tune”".

- **The card has the two parts of a brief**: `said`, the user's own words, looked up as [a quote](#what-was-agreed), and `added`, what the two concluded. The crew is told which is which: "they said", and "Theseus added, on the card they picked".
- **Only a pick sends it**, in yolo too. The pick, the word and what came of it are one commit, so no crash leaves a pick that reached nobody. From there it is a word like any other: heard between two steps, once and in order, by the parts and by later runs as well. A long run whose oldest steps no longer fit the model still sees it whole. When it comes too late, Theseus gets it back, and does not take its own lines for the user's.
- **Not for small talk, and not twice.** The host refuses a card that holds only what the brief of the work or an earlier card for its crew told already, and one that holds only what a card offered before and the user did not pick. That one comes again only when the user asks for it. Work tried again, or gone on with after a limit, is the same work here.
- **`/why word/N`** leads from what the crew was told to the pick, to the messages it is from, and to what the crew did next.

## Parts of started work

A crew may split its work into parts. What was picked covers them only as far as the card said ([`spec/Parts.tla`](../../spec/Parts.tla)).

- **The card says it first.** Where the crew only plans (its role may offer work and cannot change files or run commands, like the Navigator), the card of the offer says "it plans the work, and starts what it plans". Starting it from that card starts its own parts too, once the crew has reported that it is done. Any other crew's card promises nothing.
- **Another goal asks.** The promise covers the parts that serve the goal on the card. A part for another goal, a part of a part, and the parts of a plan that failed wait.
- **One card for all that wait.** It names each part, and says for which goal where that is another one. "Start its 3 parts" starts those three with one pick, and nothing that was planned after the card was drawn. "Stop it" ends the work with its parts.
- **The mode still counts.** In `ask` the card promises nothing, and a promise made before rests until the mode is another. In `yolo` parts start under the standing order, and no card asks.
- **A pick holds until everything is stopped.** After `/stop all` the parts that had not started are on their card again, those that a pick or the promise covered with the others ([Crew Swarm](crew-swarm.md)).
- **What is offered can start** ([`spec/DispatchAgain.tla`](../../spec/DispatchAgain.tla)). A part may wait for one that was stopped, failed or was held. Its card then says "Start again from “Ask ten readers”" and names both, and one pick starts the first again and the other after it. While something is still being stopped there is no button. `/start` with the part alone is refused before anything changes, and the reason names the line that works.
- **Work that a limit ended goes on.** The user set that limit, so the result names it and where it is set. The button under it is "Continue" and not "Try again": the crew goes on from its last step, with the whole transcript, and is told that a limit ended the work and not they. Older work that ended at the turn limit every role had once goes on the same way.
- **A plan tried again keeps its promise.** "Try again" under a plan says "it plans the work, and starts what it plans" where the mode lets it, and the pick covers just that. `/again` typed as a line has shown nothing, so its parts wait, and the answer says so.
- **Every start has a source.** `part_picks` keeps what was picked: the promise, or each part by name. A dispatch names its pick, the Ledger refuses one that the pick does not cover, and `/why task/N` shows it. A pick is written before anything acts on it, so after a crash the picked parts go out when the bridge opens, and no others.

A picked part goes as soon as fewer than `--max` crews are out, also while others are at work. Until then the card counts it as "in line".

## What holds from now on

"From now on, always commit when you are done." Said in the talk, it goes on a card with the button `Always`. One pick, and every piece of work that starts afterwards is held to it. There is no list to manage and no word to learn: a rule is changed or dropped by saying so.

- **Only their own words.** `bridge.offer({ do: 'keep', said, when, means?, replaces? })` names a quote. The host looks it up in what the user said, as for [a brief](#what-was-agreed), and keeps the whole sentence, so that no "never" is cut off. A paste of up to 400 characters without a line break counts as said, and the card says that it was pasted: tools that write down what somebody speaks paste it, and so does whoever puts a command into a sentence. A longer one, or one with line breaks, is likely a log, a page or a mail, and counts as read: `[…]` shows where it stood in what they said. When the user changed it before sending, its whole lines count as read too. What cannot be told from their own typing, a single word or a piece within a line, stays, and the card says that it was pasted. A file, a web page or a crew's report cannot become a rule.
- **What Theseus adds stands apart.** `means` is on a line of its own, "I take it as: …". When its words also stand in a file that was read or in a text that was pasted, the card says so.
- **Only a pick makes one.** No mode picks, yolo included. No crew and no dream can propose one: `canon.propose` refuses the type. The host writes the page and signs it as the Captain's proposal, and the pick approves and verifies exactly what was shown. The card says that this is a commit, and on which branch: one for each pick.
- **By the record, not by the page.** A page is a file: a crew with a shell, a pull, or a project somebody cloned can put a rule there, with a signature and a commit like Theseus's own. So work is held to the text of the last change to a page that the user decided and that was applied, as the Ledger has it (`Rules` in `crates/theseus-genesis/src/decided.rs`; `HeldTo` in [`Canon.tla`](../../spec/Canon.tla)). A rule that only a page says holds nothing: one card names all of them whole, and the user picks whether work is to be held to them. A rule whose page was changed or taken away goes on as it was picked, and a card offers to put the page back, to take its new words, or to leave it. What they pick there is in `rule_picks`, with the hash of the page they were shown; a pick for a page that reads otherwise by then does nothing. The same check decides which Principles, which Vision and which lines about a goal a crew is told the user decided; what other pages say is told apart from that.
- **Told whole, to everyone.** Every rule in force is in the first message of every crew and in what the talk is told, the newest first, and a newer one goes before an older one. Nothing chooses which rules matter. So there are at most 12, with 3,000 characters in all; past that the card asks which one to replace.
- **Nothing a person wrote is lost.** The owner writes on these pages too. A pick about a page that has text git does not have commits the page as it was found first, by itself, and that commit says that nobody approved it (`Canon::keep_found`; `NothingUncommittedLost` in [`Canon.tla`](../../spec/Canon.tla)). What a page says besides its rule is on the card and stays under the rule when its words are taken. A page put back, or replaced by a new rule, keeps only what the user approved before, and git has the rest. Text that is staged and no longer in the file stops the pick, with the reason.
- **Changing is replacing.** `replaces` names the page, and the card shows what gives way. `forget` makes a page `deprecated`; it is not deleted.
- **Work under way keeps what it was told.** A run records the rules it was given and the commit of the World they came from (`run_worlds`). `theseus why` names them with the message each was said in, also after the rule is gone.
- **A crash after the pick loses nothing.** The pick is on record first. Whoever comes next finishes it, also when nothing of it was begun.

The page is the core type `Way` ([meta-model](../ontology/meta-model.md)), in `always/`.

## Pictures

A picture goes with a message as a tag in its text, `[Image 1: error.png]`.

- **What the box shows is what is sent.** A tag gets there when the user drops a file, pastes a picture, or types the path of one. The path of a picture in a sentence gets its tag before anything is sent: if Enter finds one without, it adds the tag and waits for another Enter. Taking the tag out takes the picture out. Nothing a crew writes and no file of the project can put one there.
- **Only the pixels leave the machine.** What a file is, its content says. PNG, JPEG, GIF, WebP and drawings (SVG) are taken; each is decoded, turned upright and written anew as PNG or JPEG, so the position, the camera and anything hidden in the file stay here. Of a moving picture the first image is sent, and of a drawing a picture of it on white, made by the [guarded process](tui.md#what-is-written) that follows nothing the drawing refers to; the user is told of both. One over 4 million pixels, 6,000 on a side or 3 MB is scaled down, sharply enough for the text of a screenshot.
- **The talk shows what was sent.** Under the words, the picture is drawn from the Ledger, not from the file.
- **The same bytes every time.** The file is read when its tag appears. The bytes go into the Ledger with the message, in one commit, once by their hash. A fallback, a resumed answer and "Send it again" send those bytes, checked against the hash.
- **A model that takes no pictures is said before anything is sent.** The message goes on a card: ask another connected model this once, send it without the picture, or change it. A fallback passes over such a model.
- **A picture goes with the next 3 messages too, and then no more.** Every time it goes it is paid for, so the talk says once when it begins to go along and once when it no longer does. To show it for longer, send it again. At most 8 pictures, and 12 MB, go with a request: past that the oldest are left out first, and never a message's own. What is left out, for this or because the model takes none, is said to the model, to the user, and in the Ledger.
- **The crew of offered work is shown the latest pictures its offer was made with**, if its model takes them; the offer's card names them. Pictures of an earlier message than the one that led to the work are told as such, with the words they came with. Work that a crew hands on gets words. A picture goes to a new provider only by the user's hand: work that yolo starts by itself does not take one to a provider that was not sent it before.
- **`/why picture/N`** says which file it was, what was sent of it, which answers and crews it went to and which it was kept from. The Ledger has this in `images`, `attachments`, `message_models` and `image_sends`.

## What the model is given

- The World's articles and the role's instructions, as for any crew.
- The earlier messages and answers of this conversation. The newest 240,000 bytes are kept, not counting [pictures](#pictures); older ones stay in the Ledger.
- With each message, a brief: what ended or was decided since the last one. With the newest message only, where the ship stands: which crews are at work, which work and which Petitions and changes to the World wait, how the ship is set, and the conversations before this one. What the user said to a crew at work stands with that work, and whether it was answered. Where it stood ten messages ago would only cost tokens and mislead.
- What the bridge can do, generated from the table. `bridge.offer` answers with the words on the buttons, so an answer can name them.
- The roles, each by what it may do, generated from what each may call.

## Where it is used

| | Say something | Start an offer | Start its parts | Put it off | Stop an answer | Stop work | Go on with work cut off | Try again | Begin again | Go back |
|---|---|---|---|---|---|---|---|---|---|---|
| Bridge | a plain line | `←→` and `Enter`, or `/start` | by themselves where the card said so, else the same on their card, or `/start task/3 task/4` | the same, or `/later` | `Esc` or `/stop` | Stop it, or `/stop task/N`, `/stop all` | by itself; if it could not, Continue or `/resume`; after a limit, Continue or `/again task/N` | Try again, or `/again task/N` | `/new` | `/back` |
| Command line | `theseus say` | `theseus start task/N` | `theseus dispatch` | | `Ctrl+C` | `theseus stop task/N` | `theseus resume` | | `theseus say --new` | |

`/task <goal>` on the bridge still sets a goal without talking first.

One model of the role must be callable: in the catalog, and its provider with a credential. One that is not connected is left out of the chain. With none left, a message, an offer's start and `/task` are refused with the reason, nothing is recorded, and the words stay in the box. The questions of a first goal need no model, so there only the agreement, which sends a crew, is refused. The bridge names `/models`, `theseus say` and `theseus start` name `theseus login`.

Every answer sends the conversation so far again, so all answers go to the provider under one name, the conversation's Task. That is what its prompt cache is found by. Other runs go by their own name.

## Not built

- Pictures with `theseus say`, with a command, or with an answer to a question of a first goal.
- The promise on the command line: `theseus start` starts the work alone.
- Cards on the command line. `theseus say` prints them and says to pick on the bridge.
- A summary of what no longer fits in the window.
- Amending an offer in place. Say what should change, and Theseus offers it again.
- A Genesis that asks questions of its own. The three it asks are fixed. The crew of the first goal gets what was agreed on, and cannot read the talk before it.
