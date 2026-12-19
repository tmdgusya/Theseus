# spec/ — Theseus formal specification (TLA+)

Theseus's core protocols are **spec first** ([Daedalus' Blueprint](../world/philosophy/daedalus-blueprint.md)).
A change lands here before it lands in code, and the implementation follows only after TLC passes.

| Module | What it formalizes | Key properties |
|---|---|---|
| [AgentLoop.tla](AgentLoop.tla) | The `theseus-loop` loop: turns, result pairing, steering/follow-up, abort, a script ending the loop, budget | `PairedBeforeRequest`, `AdjacentOrdered`, `AppendOnly`, `NoStartAfterAbort`, `NoLostMessages`, `Terminates` |
| [Journal.tla](Journal.tla) | Durable execution in code mode: commit intent → effect → commit result, replay after a crash, waiting on the sovereign (park) | `OnceAtMostOnce`, `IntentBeforeEffect`, `ReplayConsistent`, `RetryableNeverInterrupted`, `ParkHasNoEffect`, `JournalAppendOnly`, `Terminates` |
| [Logbook.tla](Logbook.tla) | Logbook: citations, dream marks, signatures, corrections | `EveryEntryCited`, `DreamMarked`, `CaptainNotForged`, `CorrectionsPointBack`, `LogAppendOnly`, `CaptainLogged` |
| [Fantasy.tla](Fantasy.tla) | Fantasy tasks and lineage: run origin, anchors, admission, gate grounds | `AnchorIsReal`, `DreamNeverConsolidated`, `AdmittedDiscriminates`, `AttemptOnlyAdmitted`, `FantasyNeverGates`, `MotivatedByReality`, `AppliedIsTraceable`, `LineageAppendOnly` |
| [Dreaming.tla](Dreaming.tla) | Dreaming: when Theseus sleeps and wakes, dream phases and budget, when planks are replaced | `SailingMeansAwake`, `NoSwapWhileSailing`, `DreamWithinBudget`, `WakeOnlyAfterReport`, `PressureIsDigested`, `StagedIsApplied` |
| [SelfImprove.tla](SelfImprove.tla) | Self-improvement: rigging through the gate, hull in sovereign or YOLO mode, keel by the sovereign only (Charter Article 8) | `KeelOnlyBySovereign`, `HullSovereignWhileGuarded`, `GatesBeforeApply`, `ModeOnlyByHuman`, `ChangesAppendOnly`, `RegressionHealed` |
| [Dispatch.tla](Dispatch.tla) | The crew dispatcher: deciding proposed subtasks under an autonomy level, at most Max crews at sea, attempts down a model chain, statuses rolling up to the parent, a crash mid-swarm (Charter Articles 1, 5) | `AtMostMax`, `DepsFirst`, `SailOnlyDispatched`, `AskedFirst`, `HeldForGood`, `AttemptsBounded`, `SailingIsActive`, `ParentHonest`, `DecidedOnce`, `RetryOnlyOnError`, `Terminates` |
| [Canon.tla](Canon.tla) | Canon governance: Proposal → approval → Inscribe → verification (Charter Articles 1, 3, 4) | `SovereignPhilosophy`, `StableIsIndependentlyVerified`, `NoDeletion`, `DeprecationIsFinal`, `OnlyInscribeWrites`, `EveryProposalResolved` |

```bash
./spec/check.sh      # model-check every .cfg. Exit 1 on failure
```

## Rules

- **Action name = Rust event name.** `ToolExecutionStart`, `CommitResults` (TurnEnd), and so on. This is what lets a Ledger event trace be validated against the spec.
- **Each property names its Charter article.** Article → invariant → code is the Thread (Ariadne's Thread).
- **Check that each property has teeth.** When you add a property, plant a bug on purpose (a mutation) and confirm that TLC catches it.
  All of these mutations were caught: AgentLoop (steering injected ahead of results, tool started after an abort, a concluding script's results dropped, concluding while a call runs), Canon (verification kept after an update, Inscribe recheck skipped), Journal (once rerun, effect without intent, rerun during replay, Interrupted thrown at safe), SelfImprove (hull applied without approval in sovereign mode, keel treated like hull, gate skipped, mode switched by Theseus itself, rollback removed), Dreaming (falling asleep while sailing, not yielding when the user arrives, plank replaced while sailing, budget ignored, waking without a report, apply fairness removed), Fantasy (anchor dropped on a fantasy, dream replayed, oracle check skipped, practice used as gate grounds, motivation from fantasy alone, unadmitted task solved, anchor rewritten, applied without a gate), Logbook (writing without a citation, dream mark hidden, Captain's signature forged, entry edited in place, correction pointing to the future, duty to log the Captain's decisions removed), Dispatch (permit check removed, deciding before dependencies finish, dispatching after a dependency ended undone, parent settling without its children, autonomy ignored, retry after a report, settling while a retry is due, crews not resumed after a crash, a held decision redone).
