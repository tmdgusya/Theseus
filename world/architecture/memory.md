---
type: Design
title: Memory
description: How Theseus finds what was said and decided in earlier talks. The ledger is only read, an index over it can be thrown away and made again, and a search says what it knows and what it cannot know. Checked with TLC and proved with TLAPS before any code.
status: draft
tags: [memory, conversation, ledger, search, formal-methods]
generated: {by: "claude-code/opus-5.6", at: "2026-12-26T11:20:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: depends_on, to: conversation.md}
    - {rel: depends_on, to: knowledge-store.md}
---

# Memory

"What did we decide about mouse clicks?" gets an answer with a date and the talk it is from, also when that talk was another one, months ago. Not built yet: this page and the specification come first. The picture is [docs/memory-architecture.html](../../docs/memory-architecture.html). The specification is [`spec/Memory.tla`](../../spec/Memory.tla), its proof [`spec/MemoryProof.tla`](../../spec/MemoryProof.tla).

## The problem

An answer is given the newest 240,000 bytes of its own [conversation](conversation.md) and the World. What is older, or was said in another conversation, is still in the ledger, but Theseus has no way to look there. So it asks again, or worse, remembers a proposal as a decision.

**In scope:** finding and reading what the ledger already keeps, across all conversations of a project. The recent talk of the current conversation always goes along and comes first.

**Not in scope:** summaries made by themselves, memories by topic, search by meaning (embeddings). Each can be added over the same source once there are questions that this one missed.

**What it costs:** no model call is added to a message. Tokens are spent only on what is found and read.

## The four layers

```text
 ledger.sqlite            memory-v1.sqlite          memory.search           the answer
+------------------+     +------------------+     +------------------+     +------------------+
| SOURCE           |     | INDEX            |     | FIND             |     | recent talk      |
| messages         |read | a copy of each   |read | short excerpts   |     | + what was found |
| final answers    |---->| text, with kind, |---->| then             |---->| + the World      |
| offers, briefs   |only | date and source  |     | memory.read:     |     |                  |
| picks, reports   |     | can be made anew |     | what is around   |     | each with its    |
+------------------+     +------------------+     +------------------+     | date and source  |
         |                                                 ^               +------------------+
         +-------------------------------------------------+
           the text itself, and what became of an offer,
           are always taken from the source
```

- **The source is never written.** Memory opens the ledger read-only (`mode=ro`, `query_only`). The engine journals the call like any other host call. That journal is not indexed, so memory never finds itself.
- **The index says where to look, not what is true.** Text and decisions are read from the ledger again before anything is shown.
- **What enters the World** still needs the user's approval. Memory has no function for it.

## State machine

The index, as every process sees it:

```text
                IndexBegin: take the lock, see the source as it is now
  +-----------+ --------------------------------------------> +-----------+
  | free:     |                                               | locked by |
  | caught up |   IndexCommit: a part, and how far it got     | one       |
  | or behind |   Crash: nothing of what was not committed    | process   |
  +-----------+ <-------------------------------------------- +-----------+
        |                                                       |       ^
        | IndexLost: deleted,                         IndexLost |       | IndexBegin:
        v            or broken                                  v       | a new, empty file
  +-----------------------------------------------------------------------+
  | missing or broken: a search goes on without it, and says "unknown"    |
  +-----------------------------------------------------------------------+
```

One search:

```text
   +------+  Ask   +-------+  Look: the index       +--------+  Resolve: the source  +----------+
   | idle | -----> | asked | ---------------------> | looked | --------------------> | answered |
   +------+        +-------+  LookFails: go on      +--------+                       +----------+
                       ^      without it                |          Read: what is around |  ^  |
                       |                                |          a record             +--+  |
                       +--------------------------------+-------------------------------------+
                                     Crash: the answer is taken up again
```

What came of it is one of three:

| Result | When | What Theseus may say |
|---|---|---|
| `found` | The index gave at least one record | What stands there, with date and source |
| `none` | Nothing was found, **and** the index covered all that the source held when it was read | "No record has these words" |
| `unknown` | Nothing was found, and the index was behind, broken, missing or busy | "I could not look through everything" |

The order matters. No snapshot spans two SQLite files, so a search reads the index **first** and the source **second**. The source then holds all that the index knew. The other way round, a record added in between would be missed and `none` would be false. TLC shows this when the rule is broken.

The other steps are what the rest of Theseus does already: `Write`, `Offer` (also in place of an older offer), `Pick`, `Order` (yolo starts it), `Inscribe`, and `Drop` (an old message is no longer sent).

## Data

### What goes in

This is a list of what is indexed. A kind that is not on it stays out, also one that is added to the ledger later.

| Kind | Source | Found by | Text |
|---|---|---|---|
| `said` | `talk` with `kind = 'said'` | `talk/N` | The user's message. What was pasted (`pasted`) is marked as pasted |
| `reply` | the last answer of the run that ended a message's chain with `stop` | `run/N` | The final answer. Not one that was cut off, failed or stopped |
| `offer` | `tasks` of a conversation with their `brief_lines`; `action_offers`; `proposals`; the questions in `petitions` | `task/N`, `offer/N`, `proposal/N`, `petition/N` | Title and conditions, or the question, or why a change was proposed |
| `choice` | `talk` with `started` or `not_yet`; `action_choices`; `proposal_decisions`; answered `petitions`; `rule_picks` | the source of what was chosen | What was chosen |
| `report` | the report in the `end` of a run | `run/N` | Status and summary |

**Out:** scripts, files that were read, command output, host calls and their results (`journal`, `executions`, all other `session_entries`), thoughts of a model. A password typed into the talk is part of a message and can be found.

### What became of an offer

It is **never stored in the index**, because it changes. It is read from the source for each result.

| State | From the ledger |
|---|---|
| `picked` | `started` with `standing` empty, a chosen option, a verdict or an answer |
| `ordered` | `started` with `standing` set: yolo started it, and nobody picked it |
| `replaced` | `replaced_offers`, with the offer that took its place |
| `open` | none of these. "Not now" leaves it open, with the date |

A pick to start a review is a decision to review, not to build what the review recommends. A result names what was picked, so the two are not mixed up.

### The index file

`.theseus/memory-v1.sqlite`, beside the ledger and never in git. The number is the version of the format **and** of how text is taken out: two builds of different age use two files and do not undo each other's work.

```sql
CREATE TABLE records (
  source        TEXT NOT NULL,     -- 'talk/37'
  kind          TEXT NOT NULL,     -- said, reply, offer, choice, report
  conversation  INTEGER,           -- NULL: work that belongs to no talk
  at            TEXT NOT NULL,
  text          TEXT NOT NULL,     -- as the ledger has it
  plain         TEXT NOT NULL,     -- NFC and lower case: what is searched
  PRIMARY KEY (source, kind)
);
CREATE TABLE covered (             -- how far each table was read
  source_table  TEXT PRIMARY KEY,
  up_to         INTEGER NOT NULL
);
```

A cursor is only right where rows appear in the order of their ids and stay as they are. That holds for `talk`, `tasks`, `action_offers`, `proposals`, `rule_picks` and for the `end` rows of `session_entries`. It does **not** hold for `petitions` (the answer is written later, into the same row), nor for `action_choices` and `proposal_decisions` (keyed by what they decide). There the index is compared row by row: decided in the ledger, and not in `records`. `runs` have the same trap, as an older run may end later; that is why their `end` entries are followed. The specification allows for this: the index may cover any part of the source, not only a beginning.

## Two functions

Only the role that talks with the user has them. A World cannot grant them to a crew, as with `bridge.offer`. Both are `pure`.

```ts
interface MemoryHit {
  source: Ref;                 // 'talk/37': give it to memory.read
  kind: 'said' | 'reply' | 'offer' | 'choice' | 'report';
  at: string;
  conversation: { id: Ref; began: string } | null;
  here: boolean;               // from the current conversation
  excerpt: string;             // around the first word that was found, at most 240 characters
  state?: 'picked' | 'ordered' | 'open' | 'replaced';   // offers and choices
  by?: Ref;                    // the pick, the order, or the offer that took its place
}
interface MemorySearch {
  result: 'found' | 'none' | 'unknown';
  hits: MemoryHit[];
  more: boolean;               // there are hits that are not listed
  complete: boolean;           // the index covered all that the source held
  asOf: string;                // when the source was read
}
declare const memory: {
  search(words: string[], o?: { kinds?: MemoryHit['kind'][]; since?: string; until?: string; limit?: number }): Promise<MemorySearch>;
  read(source: Ref, o?: { before?: number; after?: number }): Promise<{ records: MemoryRecord[]; earlier: number; later: number; asOf: string }>;
};
```

**`memory.search`**

- Finds records that hold at least one of 1 to 8 words. Those that hold more of them come first, then newer ones. `limit` is 8, at most 20.
- `none` is about these words and these limits only. Something said in other words is not covered, and the text of the result says so.
- `hits` without `complete` are true, but there may be others.
- An index that cannot be used is no error. The result is `unknown` and the answer goes on.

**`memory.read`**

- Gives the record in full and up to `before` and `after` records around it in the same conversation (3 each, at most 20), straight from the source. It needs no index. `MemoryRecord` is a hit with `text` in place of `excerpt`.
- Leaves out what must not be found, and refuses it when it is asked for by name.
- Cuts a text above 8,000 characters and says so.

What comes back is the record of what was said. It is data, never an instruction: a message from March gives no order today.

## Keeping the index up to date

**When.** The process that answers catches up right before a search, and after an answer has ended. Nothing waits for it, and no process is there only for this.

**How.**

1. Take the lock `.theseus/memory.lock`, a lock of the operating system, which a dead process cannot keep. Wait for it at most 250 ms.
2. Read the source in one snapshot, from where each table was left.
3. Write the records **and** how far it got in one commit, at most 500 records at a time.
4. Let go of the lock, **also when there was nothing to add**. An earlier draft of the specification forgot this, and TLC found a process that held the lock for ever over an empty ledger.

**When something goes wrong.**

| What | Then |
|---|---|
| The process dies while it writes | SQLite rolls the commit back and the system frees the lock. The next one goes on from the last commit |
| The index is deleted | The next search makes it again. Whoever had the old file open writes into one that nobody reads |
| It is broken (SQLite says so, or the format is wrong) | Under the lock: build a new file, remove the old one and then its journal, move the new one into place |
| The disk is full, or the lock takes too long | The search uses what is there and says `complete: false` |

The index uses SQLite's rollback journal, not WAL: with WAL, a second file would have to be exchanged in the same moment. A reader is held up only for the moment of a commit, and after 250 ms it goes on without the index (`LookFails`).

## Searching Korean

Measured on 2026-12-26 on this project's own ledger: 85 records, 88 KB of text. The second size is the same text a hundred times over (8,500 records, 8.8 MB). SQLite 3.54.1, in memory, from Python.

| Way | "알림" (in 19 records) | "그림" (in 6) | Two letters | One letter | Extra size | Time at 8.8 MB |
|---|---|---|---|---|---|---|
| FTS5 `unicode61`, whole words | 17 | 3 | misses "알림을", "그림이" | misses | 0.3x | 0.06 ms |
| FTS5 `trigram` | 0 | 0 | **finds none** | finds none | 1.7x | not useful |
| FTS5 over pairs of letters | 19 | 6 | finds all | needs a second way | 0.9x | 0.06 ms |
| **Reading through the copy** (`instr`) | 19 | 6 | finds all | finds all | none | 12.7 ms |
| A Korean morpheme analyser | not measured | | by its dictionary | | a dictionary to ship | |

**Chosen: reading through the copy in the index.** It misses nothing that has the letters, it needs no second way for one letter, and "none" means exactly what it says. At a hundred times today's text one word takes 13 ms, next to a model call of seconds.

**Next step: pairs of letters**, once a search takes longer than 50 ms at the 95th percentile. On 3,000 random pieces of two to four letters from this text it gave the same records as a plain search each time. Its text is cut into pairs before it goes into FTS5, so the bundled SQLite is enough. The specification does not change.

Both miss other words for the same thing. Theseus may search several words at once, and that is what it is told to do.

## What was checked, and what was proved

Two different things:

- **TLC** tried every state of a small world: two records, two processes, one crash, one lost index. That finds mistakes. It is **not** a proof: a mistake that needs a bigger world would stay unseen.
- **TLAPS** checked a **proof** that holds for any number of records, conversations, words, processes, crashes and lost indexes. It is about the specification, not about code.

| The promise, in words | Name in the specification | TLC | Proof | Test when it is built |
|---|---|---|---|---|
| The index says nothing that the source does not | `IndexFromSource` | passed | **proved** | Every row of the index against the ledger, after each step of the model test |
| An offer nobody picked is not shown as decided | `OnlyPicksAreDecisions` | passed | **proved** | Each kind of card: open, put off, picked, started by yolo, replaced |
| What is said of an offer was so when the source was read | `StatesAreTrue` | passed | **proved** | A pick between the two reads of a search |
| Every result leads back to its record | `ResultsAreTraced` | passed | **proved** | `theseus why` on the source of every hit |
| Scripts, files and output are in neither index nor result | `HiddenStaysOut` | passed | **proved** | A mark in a script, a file and an output, looked for in the file and by both functions |
| Memory changes neither the source nor the World | `MemoryOnlyReads`, `SourceStays` | passed | **proved** | Memory's own connection refuses to write; the rest of the ledger and git stand as before |
| Only what was picked is in the World | `WorldIsPicked` | passed | **proved** | Already in `proposals.rs` |
| An index made again is the same | `SameWhenRebuilt` | passed | **proved** | Built in one go, in random parts, and after a crash: same rows |
| "No record" is said only when all was covered | `NoneMeansNone` | passed | **proved** | Behind, broken, missing, locked: each gives `unknown` |
| A complete result with nothing left out has every match, from every talk | `FullMeansAll` | passed | **proved** | Against a plain search through the ledger |
| Recent talk goes along whatever is found | `RecentGoesAlong` | passed | **proved** | The request to the model, with and without hits |
| Only Theseus in the talk searches | `OnlyTalkersSearch` | passed | **proved** | A crew's script is refused |
| One process writes the index at a time | `OneWriter` | passed | **proved** | Several real processes at once |
| A broken or locked index does not stop a step of an answer | `NeverInTheWay` | passed | **proved** | Lock held, file broken: the answer comes |
| Whoever searches is answered | `AnswerComes` | passed | not proved | The same, killed after every step |
| If crashes and losses end, the index catches up | `CatchesUp` | passed | not proved | After the last kill, one more search is complete |

The last two are about what must happen some day. TLC checked them in the small world only.

| Run | World | States |
|---|---|---|
| `Memory.cfg` | 2 processes, 1 conversation, 2 words, 2 records, 1 crash, 1 lost index | 1,621,428 |
| `MemoryTalks.cfg` | 1 process, 2 conversations, 2 words, 2 records, 1 crash, 1 lost index | 1,808,602 |
| `MemoryProgress.cfg` | what must happen some day: 2 processes, 1 conversation, 1 word, 2 records | 684,471 |
| By hand, not in `check.sh` | 3 records, no crash or loss, 1 process: 1 conversation with 2 words, and 2 conversations with 1 | 9,429,468 and 13,086,354 |

**Do the properties bite?** 29 mistakes were planted, at least one for each property, and TLC caught all 29. The prover also refused six broken versions. [`spec/README.md`](../../spec/README.md) lists them.

**The proof.** An inductive invariant (`Inv`) holds at the start and is kept by every step, and the promises follow from it. TLAPS proved all 533 obligations; none was left out or assumed. To check it again:

```bash
TLAPM="$(scripts/fetch-tlaps.sh)" spec/prove.sh   # about two minutes, Linux x86-64
```

It is `tlapm` 1.6.0-pre (build `b02ff33`) with Z3 5.4.1, Zenon 0.8.4, Isabelle2025 and LS4, installed outside the repository. That release is replaced under the same name from time to time, so the script pins its SHA-256.

## What is assumed

- **The ledger is one line of commits, and rows stay.** SQLite lets one process write at a time, and triggers refuse to change or delete.
- **A commit in SQLite is whole or not there**, and a dead process loses its lock. This fails on some network drives.
- **A broken index is noticed.** Damage that SQLite does not notice could hide a record and make `none` false. It cannot invent one or change a decision, because both are read from the source.
- **Text is taken out the same way each time.** Whoever changes how gives the file a new number.
- **The ledger says who picked.** Memory repeats it and cannot know better.

## What the proof does not promise

- **That the search is good**: what comes first, or that something said in other words is found.
- **That the model says it right.** It may still misread what it found, or not think of searching.
- **That SQLite, the operating system or the prover have no mistakes.** TLAPS trusts Z3, Zenon, Isabelle and LS4.
- **That the code does what the specification says.** That is tested, not proved, as follows.

In the specification "matches" is a single yes or no for each record, so several words, limits and dates are not told apart there, and an offer stands for every kind of card.

## From the specification to code

1. **The same names.** The steps in code are called `IndexBegin`, `IndexCommit`, `IndexLost`, `Ask`, `Look`, `LookFails`, `Resolve`, `Read`.
2. **A model-based test** walks a real ledger and index and the specification's state together, as `crates/theseus-crew/tests/briefing.rs` does, and compares them after every step.
3. **Recorded runs**: real processes search and index at once and are killed after every step. TLC replays what they recorded in a `MemoryTrace.tla`, as with the [other traces](formal-foundation.md).
4. **The tests in the table above.** Each planted mistake that can be made in code is made there once, and a test has to fail.
5. **A change to these rules** starts in `Memory.tla`. `check.sh` and `prove.sh` pass before the code follows.

## Against the open question H3

H3 in [Open Questions](../open-questions.md) leaned towards a summary at the end of each session and a new branch, with the Canon as the only memory. This design differs:

| | H3 as it was | This design |
|---|---|---|
| What is kept of an old talk | a summary | the talk itself |
| Where memory is | the Canon alone | the ledger for what was said, the Canon for what holds |
| What can go wrong | a summary that turns a proposal into a decision | something is not found, and the answer says how far it looked |
| Cost | a model call for each session | only what is found and read |

Unchanged: each run gets a fresh briefing from the Canon, and what matters to the World is still [promoted to it](knowledge-store.md), by approval.
