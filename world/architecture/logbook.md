---
type: Design
title: Logbook
description: A record of the ship's day in human language. It is not a new source of truth but a view of the Ledger and the Canon. Every sentence cites its provenance, the engine stamps signatures and dream marks, wrong lines are not erased but get a correction appended, and each watch is sealed into the Canon when it ends.
status: draft
tags: [logbook, tracing, herald, tui]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T20:00:00Z"}
theseus:
  relations:
    - {rel: derived_from, to: ../decisions/2026-12-19-logbook.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: depends_on, to: harness-engine.md}
    - {rel: depends_on, to: fantasy-tasks.md}
    - {rel: depends_on, to: dreaming.md}
---

# Logbook

> The log is never erased. A wrong line gets a single strike-through, a correction, and a signature.

## Status (build)

As of commit `2d68708` (2026-12-19):

- Built: the Ledger `logbook` table, append-only by trigger; `log.write` and `log.correct`, which refuse an entry without citations; `{ref.field}` placeholders filled from the cited record; engine-stamped signer, watch and dream mark; the Captain's entry, written in the same transaction as the Petition answer. `theseus log` prints the log, and `theseus log seal --date <day>` or `/log seal` in the TUI seals a day. [`spec/logbook-trace-check.sh`](../../spec/logbook-trace-check.sh) replays real logbooks against `Logbook.tla`.
- Built differently: a correction from the TUI is not a Petition. §6 has the details.
- Not built: sealing when a watch ends (sealing is a command), Herald watch summaries, Auditor sampling of entries, and engine-written position and weather lines. The Captain signs only Petition answers, because no approval or settings command exists yet. Dream entries come from `theseus-night`, which no command runs yet.

## 0. Why it is needed

Theseus already has every record that tracing needs. But all of them are for machines.

| Record | Character | Reader |
|---|---|---|
| Ledger / journal | Every single execution, byte by byte | The engine |
| `world/log.md` | Canon change history (OKF format) | Tools |
| `theseus why` | Answers only when asked | Someone who is curious |
| **Logbook** | **The ship's day in human language** | **The user, and the future Theseus** |

The Logbook is the **human entrance** to tracing. Every line in the log is a link, and following it leads down to the execution, journal seq, commit, and `theseus why`.

The log is **not a new source of truth.** It only puts into human language what is already in the Ledger and the Canon.

## 1. Rules taken from real ship's logbooks

| Custom at sea | Theseus |
|---|---|
| Never erase. Strike through a wrong line once and write the correction | Entries are append-only. A correction is a new entry that points to the original, and the original stays as is (plank) |
| The officer of the watch signs | The **engine stamps** the signature. It includes the Crew role and the model alias. The model cannot choose its signature |
| A line signed by the Captain belongs to the Captain | The `Captain` signature goes only on lines that record a user decision (a Petition answer, an approval, a settings change). Theseus cannot forge the Captain's signature |
| Fixed fields: time, position, heading, weather | Time · **position** (Voyage › Task, the coordinates on the chart toward the Vision) · **heading** (the Goal currently being served) · **weather** (budget, provider status, error rate) |
| Written per watch, signed and closed when the watch ends | **Day watch** and **night watch** (Dreaming). When a watch ends it is **sealed** into the Canon |
| The Captain's orders are always recorded | Every user decision goes into the log, without exception |

## 2. Not a single line embellished

The Herald is a model that writes narrative. Polishing sentences makes embellishment easy. So the log has mechanical safeguards.

1. **No sentence without provenance.** `log.write` refuses when `cites` is empty or points to a source that does not exist.
2. **Numbers and identifiers are filled from provenance.** Figures, execution IDs, and versions in a sentence are written as placeholders such as `{exec/8790#14.status}`, and the engine fills them from the cited record. The Herald never types a number itself.
3. **The engine stamps the dream mark.** If any cited source has `origin = dream`, the entry gets a ☾. A dream does not pass itself off as reality ([Fantasy Tasks & Lineage](fantasy-tasks.md)). A Petition a dream raised is a dream's question until it is answered; once answered it is the Captain's decision, and entries citing it are not marked.
4. **The Auditor checks a sample.** Each dream, some log entries are sampled and a model from a different provider checks that each sentence matches the records it cites. On a mismatch a correction entry is attached and it goes into the morning report (Article 5).

## 3. Shape

```
━━ 1219 · day watch ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
09:12  position Voyage "Repo hygiene" › Task "Issue triage"   heading Halve the maintenance load
       weather budget 72% · provider OK
09:40  gh returned an empty response. Reported as failure; retry Petition.  [exec/8790#14]
                                                     — watch Navigator (opus-5.5)
11:05  Captain's decision: retry approved.             [petition/122]  — Captain
14:20  correction ↑09:40 — the cause was an expired token.  [exec/8801#3]
                                                     — watch Scout (sonnet-5.5)
━━ 1220 · night watch ☾ ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
03:00  Fell asleep. 34 executions to digest.           [dream/57]
03:22☾ Rehearsed triageIssues candidates on 12 fantasies.  [dream/57/rehearse]
03:41  Applied procedure triageIssues@v2 (exam +3).    [imp/31]
```

- What happened inside the dream (rehearsal) is marked with ☾.
- The apply after the dream ends rests on the exam set and a real motive, so it gets no ☾.

## 4. Storage: written to the Ledger, sealed into the Canon when the watch ends

| Stage | Where | Property |
|---|---|---|
| During the watch | Ledger `logbook(id, at, watch, kind, text, cites, signer, dream, corrects)` | Append-only. Shown in the TUI in real time |
| End of the watch | Canon `world/logbook/YYYY-MM-DD.md` (OKF `type: Logbook`), git commit | **Seal**: never reopened. A correction after sealing becomes a correction entry in the next watch |

A sealed log is part of the Canon, so it is linked and searched like any other concept, and the future Theseus reads it. The log is **not input** to Replay. Replay reads the Ledger, which is the original. The log is only a summary, and this keeps summaries from being summarized again.

## 5. host API

```ts
declare const log: {
  write(e: { kind: "position" | "event" | "decision" | "weather" | "note";
             text: string;          // the engine fills {ref.field} placeholders
             cites: Ref[] }): Promise<EntryId>;                     // safe
  correct(of: EntryId, e: { text: string; cites: Ref[] }): Promise<EntryId>; // safe
};
```

- `log` is bound to every Crew role. Each writes down the work of its own watch.
- The Herald handles watch summaries and sealing.
- The engine fills `signer`, `watch`, `dream`, and `at`. They are not arguments.
- The engine copies the Captain's decisions straight from Petition response events. They do not pass through a model.

## 6. TUI

The TUI's **Log** view becomes the **Logbook** view.
- The left side lists watches (☀ day · ☾ night); the middle shows entries.
- Select a citation and press `Enter` to expand that source's `theseus why` chain.
- `c` asks for the text of a correction to the selected entry. Even the user cannot erase the log, but can correct it.
  - Status (build): the design sent this request as a Petition. The build runs `log.correct` at once as an execution of role `operator`, so the correction is a new entry signed `operator` that points to the original (commit `cac4257`). The operator's correction is never signed by the Captain, because `CaptainNotForged` in `Logbook.tla` allows the Captain's signature only on the Captain's decisions.
- When the user returns, the first screen is the log of the last night watch (the morning report).

## 7. What goes into the log

User decision (2026-12-19, recommended option adopted).

| Always one line | Grouped into the watch summary | Not in the log (Ledger only) |
|---|---|---|
| Captain's decisions (Petition answers, approvals, settings changes) | Successful executions (how many, which Task) | Individual host calls, journal seq |
| Position and heading changes (Voyage and Task start and end, Goal changes) | Trends in budget and provider status | Retries, replays |
| Failures, blocks, and their corrections | Number of new Observations | Cost per model call |
| Plank swaps and rollbacks | | |
| Falling asleep, waking, the morning report | | |

Summary lines cite provenance too. The list of grouped executions is the provenance.

## 8. What the spec guarantees

[`spec/Logbook.tla`](../../spec/Logbook.tla) explored day and night, real work, dreams, Captain's decisions, writes, and corrections together (1.61 million states). Six variants with deliberately injected bugs were each caught by the matching property.

| Property | Meaning | Variant it caught |
|---|---|---|
| `EveryEntryCited` | No entry without provenance | Writing without a citation |
| `DreamMarked` | An entry that cites a dream is marked as a dream | Hiding the dream mark |
| `CaptainNotForged` | The Captain's signature goes only on the Captain's decisions | Captain's signature on any line |
| `CorrectionsPointBack` | A correction points to an earlier entry | A correction pointing to the future |
| `LogAppendOnly` | The log is never erased or edited | Editing in place |
| `CaptainLogged` | Every Captain's decision eventually goes into the log | Dropping the duty to record |
