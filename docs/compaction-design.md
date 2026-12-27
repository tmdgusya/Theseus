# Compaction (draft)

Status: draft, 2026-12-27. Built: the reason for each step (1), folding (2) and opening a record (3). Model-checked: [`spec/Folding.tla`](../spec/Folding.tla). The new limit for the messages of a talk (4) is not built. When the user approves it, it goes into the World as `world/architecture/compaction.md`. The reasons and the research are drawn in [compaction.html](compaction.html) (Korean).

When a transcript no longer fits the model, Theseus folds old output behind the number of its record and keeps the reason for each step. It opens a record again when it needs it. Nothing is rewritten by a model.

## The problem

Measured on this project's ledger on 2026-12-27, dreams left out:

| | Talk | Work |
|---|---|---|
| Text in transcripts | 649 KB | 3.76 MB |
| Of it, output of scripts | 40% | 66% |
| Steps in which the model said something | 53 of 116 | **8 of 272** |

- **What is kept is nearly empty.** `room.rs` already leaves out the oldest steps and notes "what the model said at each". Crews say almost nothing, so the note holds the beginnings of scripts, not reasons.
- **What is cut cannot be opened.** A cut result says "all of it is in exec/7", and no host function reads `exec/7`.
- **Whole steps go at once.** The large part is old output, but the call and its reason go with it.
- **Talk has a fixed limit.** `HISTORY` is 240,000 bytes for every model, and files that were read count like words that were said.

## Scope

**In:** a reason for each step, folding, opening a record, a limit for talk that follows the model.

**Later:** the list of dropped decisions in a talk, and the list of changed files in work. Both come from the ledger. [`memory.search`](../world/architecture/memory.md) is its own work.

**Not in:** summaries written by a model, and finding a step that has fallen off the list ([edge cases](#edge-cases-put-off)).

## What the model is sent

```text
 everything fits             over 90% of the room         still over half
+--------------------+     +------------------------+     +------------------------+
| task, user's words |     | task, user's words     |     | task, user's words     |
| step 1  why        |     | step 1  why            |     | [steps 1 to 24, a line |
|         script     |     |         script         |     |  each: exec/N, why,    |
|         output     | --> |         [folded: exec/1| --> |  how it ended]         |
| ...                |     | ...                    |     | step 25 why, script,   |
| step 30 why        |     | step 30 why            |     |         [folded]       |
|         script     |     |         script         |     | step 30 why, script,   |
|         output     |     |         output         |     |         output         |
+--------------------+     +------------------------+     +------------------------+
                             1. FOLD old output             2. DROP the oldest steps
```

Both stop at half the room, as today, so it happens seldom and the start of what is sent stays the same in between. A provider's cache holds until the next time.

What is sent is worked out from the transcript and the model each time, never from an earlier shortened version. So a fold is never folded, a run that resumes sees the same, and the transcript stays whole.

## 1. A reason for each step

The `run` tool gets a second parameter:

```json
{
  "why":  "One sentence: what you want to find out or change with this, and why now.",
  "code": "The TypeScript to run."
}
```

- `why` is required in the schema. The order of the two is not promised: keys go out in the order of the alphabet, `code` first.
- A call without it **still runs**. A missing sentence never fails work. The line shows what the model said and the `why`, and where there is neither, how the script begins, as before.
- It is a field and not a comment in the script: every provider has tool parameters, it is kept in the transcript already, and nothing has to be parsed out of code.
- It is not evidence. It says what the model meant to do; `exec/N` says what happened.
- The TUI may show it as the name of the step.

## 2. Folding

Only the **result** of a call is folded. What the model said, its script and its `why` are sent as they were, and so are the thinking blocks some providers sign.

```text
{"exit":[101],"folded":"This result is not shown whole any more (48210 characters); exec.read(\"exec/41\") opens it. It began:\ncode: 101\nstdout: running 38 tests\n…\nand ended:\n…\ndatabase is locked (5)\n","ref":"exec/41"}
```

| Kept | From | Limit |
|---|---|---|
| `ref` | the result | whole |
| `error` | the result | 600 characters |
| `exit`: the exit codes of `sh` that were not 0 | the journal, written into the result when it is made | 10 |
| how it began and how it ended | the result | 200 characters each |

- In this order, and only until half the room is free:
  1. results older than those of the newest 5 steps are folded, the oldest first
  2. the oldest steps are left out, down to the newest 5
  3. the results of those are folded, all but the newest
  4. steps are left out down to the newest, which always stays whole

  Without 3, a few long results would push out every reason before them, and then each other.
- A result under 1,000 characters is not folded, nor one whose fold would take no less.
- Pictures in a result stay: `exec.read` cannot open one.
- No model decides what matters. Where the first and last lines miss it, the record can be opened.

The note that stands for the steps left out has one line for each:

```text
- step 12 (exec/41, exit 101): Run the lock test alone, to see whether the order of locks is the cause
```

The note keeps its limit of a tenth of the room, newest lines first, and ends with "steps 1 to N came before those".

Folding alone would take the output in finished work from 2.50 MB to 1.14 MB (54% less), with the newest 10 results whole and older ones at 500 bytes. That is a calculation over the ledger, not a trial, and says nothing about the quality of the work.

## 3. Opening a record

```ts
declare const exec: {
  read(ref: Ref, o?: { find?: string; from?: number; lines?: number }): Promise<{
    ref: Ref; why: string | null; status: string;
    at: string;           // when the script ended
    text: string;         // the lines asked for, each with its number
    total: number;        // lines in the whole record
    next: number | null;  // read on from there with `from`; null: that was all
  }>;
};
```

- **How a record is found:** by its number, the primary key of `executions`. No matching is involved. Which number to open is read from the `why` beside it.
- **`find`** gives the lines that hold a text, with 2 lines around each. Plain text, no patterns.
- **Never more than 200 lines, unless asked for, nor 8,000 characters at once**, or opening would undo the fold. A line over 1,000 characters goes on in the next, so nothing is out of reach.
- **Text is laid out for reading.** A record is JSON, in which 1,900 lines of output are one line. Each string with line breaks becomes a block of its own, headed by where it was (`a.stdout`). Without this, `find` and `from` would be useless.
- **Only records of the same Task.** A retry can open what the attempt before it did, and a talk what it ran itself. Any other number is refused, in the same words whether it is of other work or there is none.
- It is `pure`, and every role has it, Theseus in the talk too. A record is what was true **then**: for a file, `fs.read` says how it stands now, and the declaration the model sees says so.

## 4. Talk

The same folding, before anything is dropped:

1. The limit is half of the model's room and no longer a constant.
2. Over it, results in old exchanges are folded.
3. Still over it, the oldest exchanges are dropped whole, down to half of the limit, as today.

The words of the user and the answers of Theseus are never folded. Until `memory.search` is built, what is dropped cannot be looked up from the talk, as today.

## What must hold

In [`spec/Folding.tla`](../spec/Folding.tla), before any code that folds ([Charter](../world/philosophy/charter.md), article 7). TLC went through 272,128 states, and caught each of 21 planted mistakes.

| Promise | Name |
|---|---|
| The transcript never changes; only what is sent is shorter | `TranscriptStays` |
| The task and what a person said are always sent whole | `WordsStay` |
| The newest step is always sent, and no call without its result | `NewestStays`, `PairedAlways` |
| Every fold names a record that exists and that this Task may open | `FoldsOpen` |
| What opens is what was recorded | `OpensTheSame` |
| No record of another Task is opened | `OwnRecordsOnly` |
| The same transcript and model give the same request | `SameWhenResumed` |
| No step is dropped while an old result could still be folded | `FoldBeforeDrop` |
| The newest 5 are folded only when dropping all before them was not enough | `NewestFoldedLast` |
| It fits, unless only the newest step is left | `ItFits` |
| Every step is sent, has a line or is counted | `NothingHidden` |
| Less is sent only when the room is full, and until then a request begins with all of the last one | `OnlyWhenFull`, `StartStays` |
| A finished record never changes | `RecordsStay` |

TLC is enough here. The proof with TLAPS was [an exception for memory](../world/decisions/2026-12-26-memory-is-proved.md).

## Edge cases put off

**A step that has fallen off the list.** With thousands of steps, the note runs out of room and the oldest lines go. Theseus then sees only "steps 1 to N came before those". It can still open a number it knows, but it has no list to find one in. This is accepted: the longest work so far had about 60 steps, and a 200K model has room for some 270 lines of 150 bytes.

*Look at it again when* a run in the ledger has a note that left lines out. Then choose between a search over the `why` of its own steps and a checkpoint: what is established, each with its `exec/N`, apart from what is only planned.

| Other cases | What happens |
|---|---|
| The model does not think of opening a record | It goes on with the line it has. How often records are opened is measured |
| The same record is opened again and again | Allowed. Each opening is a step and is folded in its turn |
| A script that never ended (`running`) has no result | Refused: it has not ended, so there is nothing to read yet |
| A single result fills the room | Cut in the middle, as today, and now it can be opened |
| Old transcripts have no `why` | The line shows what the model said or how the script begins |
| The provider still says "too long" | Less is sent, up to 12 times, as today |
| A picture in an old result | It stays until its step is left out |

## Order of work

| | What | Done when |
|---|---|---|
| 1 | `why` in the `run` tool | Works on each provider's wire format; a call without it still runs; how many steps have one is measured on real work |
| 2 | `spec/Folding.tla` | TLC passes, and each planted mistake is caught |
| 3 | `exec.read` | Reads by line and by `find`; refuses another Task's record; stays under its limit |
| 4 | Folding in work | Long transcripts fit; the model-based test follows the specification; a resumed run sends the same |
| 5 | Folding and the new limit in talk | A talk full of file reads keeps more of what was said than today |

4 does not ship without 3: a fold that cannot be opened is a deletion.

**Does it help?** Take real work that ran long, stop it at the same step, and let it go on several times with today's way and with this one. Compare whether it kept its direction, how many steps it repeated, how often it opened a record, and the tokens for the whole task.

## Decided by the user, 2026-12-27

1. **The results of the newest 5 steps stay whole** as long as they fit. The studies used 5 to 10.
2. **Folding starts at 90% of the room**, as leaving out does today. Earlier would cost less on a 1M model, but takes output away that still fits.
3. **Only records of the same Task may be opened.** Parts of split work cannot open those of the whole.
4. **A step that has fallen off the list is an edge case**, put off until it happens.
