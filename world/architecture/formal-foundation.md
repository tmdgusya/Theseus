---
type: Design
title: Formal Foundation (TLA+)
description: How Theseus specifies its core protocols in TLA+ first, checks them with TLC, and validates implementation traces against the spec.
status: stable
tags: [formal-methods, tla, tlc, verification]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: depends_on, to: harness-engine.md}
---

# Formal Foundation (TLA+)

This is how [Daedalus' Blueprint](../philosophy/daedalus-blueprint.md) is implemented. The specs live in [`spec/`](../../spec/README.md) at the repository root.

## Status (build)

As of commit `2d68708` (2026-12-19), `spec/check.sh` checked 12 models: 8 of the specs marked passed below and 4 `*Trace.tla` modules. `Conversation.tla`, `ConversationActs.tla`, `ConversationAnswers.tla`, `StandingOrder.tla`, `DispatchLevels.tla`, `Genesis.tla`, `Connection.tla` and `Connect.tla` made it 20 on 2026-12-25, `CanonCrash.tla`, `Pictures.tla` and `Briefing.tla` 23, `Changes.tla`, `Parts.tla`, `DispatchParts.tla` and `GenesisTalk.tla` 27, `OfferAnew.tla` 28, `CanonRules.tla`, `Goals.tla` and `Opening.tla` 31, `DispatchAgain.tla` 32, `Words.tla`, `WordsAgain.tla` and `WordsAnswered.tla` 35, `StoppedWork.tla` and `BeforeYolo.tla` 37, `DreamingUncapped.tla` 38, and `TalkBehind.tla` and `PassedOn.tla` 40. All 40 pass. [`spec/README.md`](../../spec/README.md) lists them with their state counts.

- Corrected in the catalog: `Dispatch.tla` was planned and is now built and checked, with 9 mutations caught (commit `69e39c5`). Its row now names Charter Articles 1 and 5, as the spec does, in place of Article 6. `AgentLoop.tla` gained `Conclude` and `SpendExhausted`, and `AgentLoop.cfg` now reaches 2,642 states. The extended-model count of 519,282 states predates both actions and was not measured again.
- Trace validation is built differently from §3. There is no Ledger `events` table. Four scripts drive the real binary through test scenarios with a crash injected at every event, export each run as a trace, and have TLC replay it in a `*Trace.tla` module: `trace-check.sh` (Journal), `logbook-trace-check.sh`, `loop-trace-check.sh` and `dispatch-trace-check.sh`. Each keeps a list of known gaps that TLC must keep rejecting. A gap that starts to pass fails the check until its scenario moves to the passing list. The lists are empty now. The loop, logbook and dispatch checks found four real bugs, and all four are fixed.
- `Connection.tla`, `Connect.tla`, `Conversation.tla`, `ConversationActs.tla`, `Briefing.tla`, `TalkBehind.tla`, `PassedOn.tla`, `Words.tla`, `Parts.tla`, `Dreaming.tla`, `Fantasy.tla` and `SelfImprove.tla` are tied to code by model-based tests instead of trace checks.
- CI runs `spec/check.sh` and all four trace checks on every push.
- `Thread.tla`, `Petition.tla` and `Ledger.tla` are still planned. The Logician role exists, but no World has used it to attach `verified: process:tlc` yet.

- Added on 2026-12-25: `Genesis.tla`. A model-based test ties it to `theseus-genesis`. `GenesisTalk.tla` extends it and has no such test; a test on the bridge walks its one path.
- Added on 2026-12-25: `Opening.tla`. A model-based test ties it to `theseus-ledger`.

## 1. Spec catalog

| Module | What it formalizes | Charter | Status |
|---|---|---|---|
| `AgentLoop.tla` | The `theseus-loop` loop (turns, result pairing, steering, abort, a script's report ending the loop, a limit on turns or spend where the user set one, going on from a loop that a limit ended) | Articles 3·5·6 | ✅ TLC passed (27,348 states, 5 mutations caught) |
| `Journal.tla` | Code mode durable execution: intent → effect → outcome, replay after a crash, park | Articles 1·3·4·5·6 | ✅ TLC passed (17,821 states, 4 mutations caught) |
| `Logbook.tla` | Logbook: provenance citations, dream marking, no forged Captain signatures, corrections are appended, Captain decisions recorded | Articles 1·2·3·5 | ✅ TLC passed (1,612,416 states, 6 mutations caught) |
| `Fantasy.tla` | Fantasy tasks and lineage: real anchors, a dream never becomes knowledge, a gate, or a motive, oracle discrimination, immutable lineage | Articles 2·4·8 | ✅ TLC passed (659,749 states, 8 mutations caught) |
| `Dreaming.tla` | Dreaming: conditions for sleep, user and Crew come first, budget, report, no plank replacement during a voyage; without a budget, `DreamingUncapped.tla` | Articles 1·5·6·8 | ✅ TLC passed (1,226 states each, 11 mutations caught) |
| `SelfImprove.tla` | Self-improvement: rigging, hull, keel, gates, hull mode, regression rollback | Articles 1·3·4·7·8 | ✅ TLC passed (104,120 states, 5 mutations caught) |
| `Canon.tla` | Proposal → approval → Inscribe → verification, a crash between a decision, its commit and the record of it (`CanonCrash.tla`), and a rule whose page anybody may write on (`CanonRules.tla`) | Articles 1·3·4·5 | ✅ TLC passed (285,093, 133,755 and 21,706 states, 29 mutations caught) |
| `Genesis.tla` | Creating the World: questions, one card, stepping back and starting over, what each answer holds for, the agreement, then the writing in one commit; hand edits, crashes and branch switches | Articles 1·5·6 | ✅ TLC passed (580,444 states, 29 mutations caught) |
| `GenesisTalk.tla` | [The talk around a first goal](conversation.md#before-there-is-a-world): an answer before there is a World, read-only and counted; a goal that comes out of it by a pick; one conversation before and after | Articles 1·2·3·6 | ✅ TLC passed (2,227,952 states, 9 mutations caught) |
| `Thread.tla` | Goal graph: no orphans; when a parent is deprecated, children are propagated to review | Article 2 | Planned |
| `Dispatch.tla` | Swarm: DAG dependencies, concurrency limits, autonomy gates, provider fallback, retries, one Task stopped, a crash mid-swarm | Articles 1·5 | ✅ TLC passed (662,379 states, 21 mutations caught); with a level that changes, `DispatchLevels.tla` (710,554 states, 6 caught) |
| `Conversation.tla` | [Conversation](conversation.md): ordered answers, offers only the sovereign starts, work they stop or try again, results that come back, a crash | Articles 1·2·3·5 | ✅ TLC passed (558,657 states, 21 mutations caught); with the autonomy modes, `StandingOrder.tla` (2,168,534 states, 8 caught); with work offered anew, `OfferAnew.tla` (1,463,812 states, 7 caught); with stopped work offered again, `StoppedWork.tla` (511,476 states, 4 caught) |
| `ConversationActs.tla` | [Conversation](conversation.md): what the bridge can do, offered on a card; it runs only after the sovereign picked it, once at most, whatever the settings | Articles 1·2·5·8 | ✅ TLC passed (134,748 states, 12 mutations caught) |
| `BeforeYolo.tla` | [The question before yolo](conversation.md#the-question-before-yolo): Shift+Tab only asks, and a pick on what could be read enters yolo | Article 1 | ✅ TLC passed (592 states, 10 mutations caught) |
| `Parts.tla`, `DispatchParts.tla`, `DispatchAgain.tla` | [Parts of started work](conversation.md#parts-of-started-work): a pick starts the parts its card promised or named, and no others; once everything is stopped, nothing goes on until the user says so; what is offered can start | Articles 1·2·5 | ✅ TLC passed (61,201, 784,985 and 1,596,953 states, 12, 18 and 8 mutations caught) |
| `Briefing.tla` | [Conversation](conversation.md#what-was-agreed): the brief on a card reaches every run of the work, whole and in whose words | Articles 1·2·3·5 | ✅ TLC passed (1,243,312 states, 10 mutations caught) |
| `TalkBehind.tla`, `PassedOn.tla` | [The talk behind the work](conversation.md#the-talk-behind-the-work) can be read by its crew, and orders nothing; [what the talk settles later](conversation.md#passed-on-from-the-talk) reaches a crew at work by a pick alone | Articles 1·2·3·5 | ✅ TLC passed (1,527,116 and 2,436,736 states, 10 and 14 mutations caught) |
| `Words.tla`, `WordsAgain.tla`, `WordsAnswered.tla` | [What is said to a crew at work](conversation.md#said-to-a-crew-at-work) is heard between two steps, once and in order, or goes to Theseus | Articles 1·3·5·6 | ✅ TLC passed (3,038,276, 7,501,221 and 22,254 states, 18 mutations caught) |
| `Connection.tla` | A request's credential: one stored sign-in shared by crews in several processes, rotation, crash, logout | Articles 1·6 | ✅ TLC passed (26,447 states, 7 mutations caught) |
| `Connect.tla` | `/models` on the bridge: provider, key or sign-in, model; leaving ends a sign-in, late outcomes change nothing | Articles 1·5 | ✅ TLC passed (80,912 states, 13 mutations caught) |
| `Opening.tla` | Opening the ledger while others write it: only a process with something to write waits for the lock, and it says so when it waited in vain; crash, older and newer builds | Articles 3·5 | ✅ TLC passed (35,919 states, 11 mutations caught) |
| `Petition.tla` | Pause and resume while awaiting approval, crash recovery, no lost responses | Article 1 | Planned |
| `Ledger.tla` | Event persistence barrier, no re-execution after a crash (especially important under YOLO) | Articles 3·5 | Planned |

## 2. Workflow — the spec comes first

```
 idea for a change
     │
     ▼
 ① edit spec/*.tla ──▶ ② ./spec/check.sh (TLC) ──fail──▶ read the counterexample (trace), back to ①
     │ pass
     ▼
 ③ mutation check: deliberately break the new property and confirm TLC catches it
     ▼
 ④ Rust implementation (action name = event name)
     ▼
 ⑤ trace validation: check the Ledger event sequences of tests and real runs against the spec
```

- If `spec/check.sh` fails in CI, the change cannot be merged.
- A counterexample trace becomes a Rust regression test as is (replaying the same event sequence with the mock provider).

## 3. Connecting spec and code

| Spec | Rust |
|---|---|
| Action `ToolExecutionStart(i)` | `AgentEvent::ToolExecutionStart { call_id }` |
| Action `CommitResults` | `AgentEvent::TurnEnd` (batch commit of results) |
| Variable `transcript` | The current branch of the session tree |
| Invariant `NoLostMessages` | Test assertions + runtime debug assertions |

**Trace validation**: the Ledger `events` table has the same shape as the spec's action sequence.
A recorded trace is converted into TLC input to check that the trace is a behavior of the spec (using a separate `*Trace.tla` module that binds the spec to the trace).
This is how we confirm that the implementation has not departed from the spec, even in an environment mixing real providers and real tools.

## 4. The formal foundation in user Worlds

- The ontology has a core type `Specification`. Its `resource` points to a `.tla` file, and `theseus.properties` holds the list of properties.
  The `formalizes` relation points to the target concept (Decision, Kind, Charter).
- The **Logician Crew** turns the protocols and state machines of the user's project into specs and runs TLC.
  When they pass, `verified: [{by: "process:tlc", at: …}]` is attached. This counts as independent verification ([Charter Article 4](../philosophy/charter.md)).
- When a counterexample appears, the Logician proposes it to the Canon as an `Observation` (type) + `Risk`. It is a Minotaur found by the model checker.

## 5. Tools

- TLC (tla2tools.jar, Java 17+): the default model checker. In use now.
- Apalache (symbolic, SMT-based): a candidate for specs with large state spaces or for proving inductive invariants.
- Quint: a modern syntax built on TLA. A candidate to evaluate for how easy it is for LLMs to write ([open question F1](../open-questions.md)).
