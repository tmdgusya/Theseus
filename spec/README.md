# spec/: Theseus formal specification (TLA+)

Theseus's core protocols are **spec first** ([Daedalus' Blueprint](../world/philosophy/daedalus-blueprint.md)).
A change lands here before it lands in code, and the implementation follows only after TLC passes.

```bash
./spec/check.sh                 # model-check all 16 models (every .cfg). Exit 1 on failure
./spec/trace-check.sh           # replay real runs of the binary against Journal.tla
./spec/logbook-trace-check.sh   # ... against Logbook.tla
./spec/loop-trace-check.sh      # ... against AgentLoop.tla
./spec/dispatch-trace-check.sh  # ... against Dispatch.tla
```

The scripts need Java and `tla2tools.jar`. Set `TLA2TOOLS` to the jar, or get one with `TLA2TOOLS="$(scripts/fetch-tla.sh)"`.

## The 16 models

`spec/check.sh` checks one model per `.cfg` file. Twelve are protocol specs. Four are `*Trace.tla` modules that bind a spec to a small block of recorded traces kept in the module, so every `check.sh` run also replays those traces. The state counts are from a `spec/check.sh` run on 2026-12-25.

| Module | What it formalizes | Key properties | States |
|---|---|---|---|
| [AgentLoop.tla](AgentLoop.tla) | The `theseus-loop` loop: turns, result pairing, steering and follow-up, abort, a script's report ending the loop (`Conclude`), a budget running out from outside the run (`SpendExhausted`) | `PairedBeforeRequest`, `AdjacentOrdered`, `AppendOnly`, `NoStartAfterAbort`, `NoLostMessages`, `Terminates` | 2,642 |
| [Journal.tla](Journal.tla) | Durable execution in code mode: commit intent, then effect, then commit result; replay after a crash; waiting on the sovereign (park) | `OnceAtMostOnce`, `IntentBeforeEffect`, `ReplayConsistent`, `RetryableNeverInterrupted`, `ParkHasNoEffect`, `JournalAppendOnly`, `Terminates` | 17,821 |
| [Logbook.tla](Logbook.tla) | Logbook: citations, dream marks, signatures, corrections | `EveryEntryCited`, `DreamMarked`, `CaptainNotForged`, `CorrectionsPointBack`, `LogAppendOnly`, `CaptainLogged` | 1,612,416 |
| [Fantasy.tla](Fantasy.tla) | Fantasy tasks and lineage: run origin, anchors, admission, gate grounds | `AnchorIsReal`, `DreamNeverConsolidated`, `AdmittedDiscriminates`, `AttemptOnlyAdmitted`, `FantasyNeverGates`, `MotivatedByReality`, `AppliedIsTraceable`, `LineageAppendOnly` | 659,749 |
| [Dreaming.tla](Dreaming.tla) | Dreaming: when Theseus sleeps and wakes, dream phases and budget, when planks are replaced | `SailingMeansAwake`, `NoSwapWhileSailing`, `DreamWithinBudget`, `WakeOnlyAfterReport`, `UserNeverWaits`, `SleepBeforeAutonomy`, `PressureIsDigested`, `StagedIsApplied` | 1,226 |
| [SelfImprove.tla](SelfImprove.tla) | Self-improvement: rigging through the gate, hull in sovereign or auto mode, keel by the sovereign only (Charter Article 8) | `KeelOnlyBySovereign`, `HullSovereignWhileGuarded`, `GatesBeforeApply`, `ModeOnlyByHuman`, `ChangesAppendOnly`, `RegressionHealed` | 104,120 |
| [Connection.tla](Connection.tla) | How a request gets its credential: one refresh at a time across processes, a rotated token is stored, a stored credential owns its provider | `OneRefresh`, `StoredIsValid`, `LogoutSticks`, `StoredOwnsProvider`, `OnlyFreshIsUsed`, `RefreshOnlyStale`, `Settles` | 26,447 |
| [Connect.tla](Connect.tla) | Connecting a model on the bridge (`/models`): alias, provider, key or sign-in, model; stepping back and leaving; outcomes of background jobs that arrive late | `LeavingIsPossible`, `LeavingEndsSignIn`, `OneSignIn`, `WaitsForItsJob`, `LateChangesNothing`, `AliasByChoice`, `SecretDropped` | 80,912 |
| [Dispatch.tla](Dispatch.tla) | The crew dispatcher: deciding proposed subtasks under an autonomy level, at most Max crews at sea, attempts down a model chain, statuses rolling up to the parent, a crash mid-swarm (Charter Articles 1, 5) | `AtMostMax`, `DepsFirst`, `SailOnlyDispatched`, `AskedFirst`, `HeldForGood`, `AttemptsBounded`, `SailingIsActive`, `ParentHonest`, `DecidedOnce`, `RetryOnlyOnError`, `Terminates` | 84,742 |
| [Conversation.tla](Conversation.tla) | The conversation: messages answered one at a time and in order, work offered and started only by the sovereign, results that come back, a Petition talked over, a crash (Charter Articles 1, 2, 3, 5) | `NoWorkUnasked`, `AnsweredInOrder`, `OneReplyAtATime`, `OfferIsTraced`, `ResultTold`, `TalkDecidesNothing`, `LogAppendOnly`, `RepliesFinal`, `EveryMessageSettled`, `StartedWorkComesBack` | 105,930 |
| [Canon.tla](Canon.tla) | Canon governance: Proposal, approval, Inscribe, verification (Charter Articles 1, 3, 4) | `SovereignPhilosophy`, `StableIsIndependentlyVerified`, `NoDeletion`, `DeprecationIsFinal`, `OnlyInscribeWrites`, `EveryProposalResolved` | 113,940 |
| [Genesis.tla](Genesis.tla) | Genesis: the first goal, a few questions, one card, the agreement, then the World written plank by plank and the first Task started; a hand edit, a crash and a branch switch at any point (Charter Articles 1, 5, 6) | `NothingBeforeAgreement`, `AgreedWasShown`, `WrittenIsWhatWasAgreed`, `SkippedIsNotSettled`, `HandIsKept`, `OneFirstTask`, `OverIsOver`, `BegunWhereNoneIs`, `AnswersAreKept`, `AgreementIsCarriedOut` | 40,808 |
| [JournalTrace.tla](JournalTrace.tla) | Journal bound to 4 recorded crash scenarios, one per way a call is settled on resume | The Journal invariants, along each trace | 96 |
| [LogbookTrace.tla](LogbookTrace.tla) | Logbook bound to recorded logbooks of the binary | The Logbook invariants, along each trace | 38 |
| [AgentLoopTrace.tla](AgentLoopTrace.tla) | AgentLoop bound to recorded loop runs | The AgentLoop invariants, along each trace | 95 |
| [DispatchTrace.tla](DispatchTrace.tla) | Dispatch bound to recorded dispatches, each with its own constants (Tasks, dependencies, `--max`, `--autonomy`) | The Dispatch invariants, plus one Voyage proposal per L2 Task | 114 |

## The four trace checks

A trace check runs the real `theseus` binary through a set of scenarios, exports what happened as traces, and puts those traces in place of the sample block of a `*Trace.tla` module. TLC then replays every trace event by event with the spec's own actions. An event that the spec does not allow in the state reached so far leaves no successor, so TLC reports a deadlock, and the script names the scenario and the event.

Each check also keeps a list of known gaps: scenarios in which the binary is known to break the spec. TLC must keep rejecting each one. If a known gap starts to pass, the check fails until its scenario moves to the passing list. All four gap lists are empty now.

| Script | Spec | Scenarios | What it catches |
|---|---|---|---|
| [trace-check.sh](trace-check.sh) | `Journal.tla` | `crates/theseus/tests/crash_matrix.rs`: no crash, a crash at each crash point, and each pair of crash points (241 traces) | A `once` effect that runs again after a crash, an effect without a committed intent, a replay that returns a different result. A planted rerun of a `once` call makes it fail. |
| [logbook-trace-check.sh](logbook-trace-check.sh) | `Logbook.tla` | `crates/theseus/tests/logbook_trace.rs`: waking, dream and gate citations, corrections, answered Petitions, a crash, a crew run | Forged Captain signatures, missing dream marks, entries without citations, corrections that do not point back. It found a real bug: an entry that cited an answered Petition got a dream mark while the Captain's entry for the same record did not (fixed in 31f067b). |
| [loop-trace-check.sh](loop-trace-check.sh) | `AgentLoop.tla` | `crates/theseus/tests/loop_trace.rs`: the binary on canned turns, crashed after every loop event and resumed, plus steering and abort in process (147 runs at 90dac69), and budget stops | A dropped tool result, even when the Ledger heals itself, steering injected ahead of results, a tool started after an abort. It found a real bug: an answer that finished streaming after an abort was still committed (fixed in 31f067b). |
| [dispatch-trace-check.sh](dispatch-trace-check.sh) | `Dispatch.tla` | `crates/theseus/tests/dispatch_trace.rs`: `theseus dispatch` on a parent Task's proposed children, swarms under a cap, L0, L1 and L2 gates, fallback retries, independent auditors, a crash after every crew, loop and gate event followed by a new dispatch (338 traces at 09225ab) | More crews at sea than `--max`, a Task sailing before its dependencies, a decision made twice, a retry after a report. It found two real bugs: a Task held while a dependency was still at sea, and a gate crash that asked the sovereign twice (both fixed in 09225ab). |

CI runs `spec/check.sh` and all four trace checks on every push.

`Genesis.tla` is tied to code by a model-based test too: a BFS of the state machine in `theseus-genesis` reaches exactly TLC's 40,808 states over the same 72,112 steps. `crates/theseus-genesis/tests/disk.rs` then stops the real writer before every step, and between a file and its commit, on a real git repository and ledger.

`Conversation.tla` is tied to code by a model-based test too: `crates/theseus-ledger/tests/conversation.rs` walks the store and the spec's state together and checks that the store accepts a step exactly when the spec enables it. `crates/theseus/tests/conversation.rs` kills the real binary after every loop event of an answer and of the work it offered.

The night specs are tied to code by model-based tests instead of trace checks. In `theseus-dream`, a BFS of the Rust scheduler reaches exactly TLC's 1,226 `Dreaming.tla` states. In `theseus-fantasy`, a model test drives all ten `Fantasy.tla` actions through the implementation. In `theseus-improve`, a 10,000-step refinement test checks that the store accepts a step exactly when `SelfImprove.tla` enables it, and `crates/theseus-improve/mutants.sh` confirms that three planted bugs are caught.

In `theseus-ai`, the steps of a request in `Connection.tla` are a pure state machine (`src/auth/machine.rs`) that the credential store runs. A BFS of that same machine in the spec's world reaches exactly TLC's 26,447 states and 134,822 labelled edges, and four broken variants of it are caught.

In `theseus-tui`, the flow of `Connect.tla` is a pure state machine (`src/connect.rs`) that the TUI feeds with keys and with what the engine reports. A BFS of that same machine in the spec's world reaches exactly TLC's 80,912 states and 720,096 labelled edges, and five broken variants of it are caught.

## Rules

- **Action name = Rust event name.** `ToolExecutionStart`, `CommitResults` (TurnEnd), and so on. This is what lets a recorded event trace be validated against the spec.
- **Each property names its Charter article.** Article, then invariant, then code is the Thread (Ariadne's Thread).
- **Check that each property has teeth.** When you add a property, plant a bug on purpose (a mutation) and confirm that TLC catches it.
  All of these mutations were caught: Conversation (work sailing before it was started, one offer started twice, a message answered out of order or twice, an answer not taken up after a crash, a result never told, talk that answers a Petition, an offer without its message, a rewritten log, a settled answer reopened), AgentLoop (steering injected ahead of results, tool started after an abort, a concluding script's results dropped, concluding while a call runs), Canon (verification kept after an update, Inscribe recheck skipped), Journal (once rerun, effect without intent, rerun during replay, Interrupted thrown at safe), SelfImprove (hull applied without approval in sovereign mode, keel treated like hull, gate skipped, mode switched by Theseus itself, rollback removed), Dreaming (falling asleep while sailing, not yielding when the user arrives, plank replaced while sailing, budget ignored, waking without a report, apply fairness removed, a crew of the user's kept in port, a crew that sails past a full pile of experience with nobody aboard), Fantasy (anchor dropped on a fantasy, dream replayed, oracle check skipped, practice used as gate grounds, motivation from fantasy alone, unadmitted task solved, anchor rewritten, applied without a gate), Logbook (writing without a citation, dream mark hidden, Captain's signature forged, entry edited in place, correction pointing to the future, duty to log the Captain's decisions removed), Dispatch (permit check removed, deciding before dependencies finish, dispatching after a dependency ended undone, parent settling without its children, autonomy ignored, retry after a report, settling while a retry is due, crews not resumed after a crash, a held decision redone), Connect (no step back while a key is stored, no way out during a sign-in, leaving without cancelling the job, keying a provider beside its running sign-in, a second sign-in from the first one's screen, a late question that opens a screen, a late outcome that moves the flow or sets an alias, a model set although its provider is no longer ready, signing in that sets the alias by itself, every choice for `deep` overwriting `fast`, a typed key that survives Esc or stays behind while it is stored), Genesis (agree to an unseen card, write over a hand edit, task created again after a crash, skipped vision vouched, skipped rule written, task before the world, written before agreement, card edited after agreement, crash loses answers, nobody takes the pen again after a crash, no yielding to the hand, begun though another branch has a World, a finished Genesis asking again, planks of another branch taken for this one's).
