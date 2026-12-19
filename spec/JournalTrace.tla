---------------------------- MODULE JournalTrace ----------------------------
(***************************************************************************)
(* Trace validation for Journal: every run of the real `theseus` binary    *)
(* must be a behavior of the spec.                                         *)
(*                                                                         *)
(* Traces holds observed event sequences, one per crash scenario, written  *)
(* by crates/theseus/tests/crash_matrix.rs (export_traces_for_tlc). Each   *)
(* event is matched to the Journal action of the same name, with its seq   *)
(* and its result (abstracted to a short hash) pinned. TraceResults, every *)
(* result the code produced, is bound to Journal's Results in the cfg. An  *)
(* event the spec does not allow in the state reached so far leaves no     *)
(* successor: TLC reports a deadlock and prints the trace and position.    *)
(* The Journal invariants are checked along every trace as well.           *)
(*                                                                         *)
(* The block below keeps four recorded traces, one per way a call is       *)
(* settled on resume, so spec/check.sh validates them on every run.        *)
(* spec/trace-check.sh replaces the block with every scenario of a fresh   *)
(* run of the binary (241 traces) and checks those. To refresh the block,  *)
(* run the exporter with THESEUS_TRACE_SET=sample.                         *)
(***************************************************************************)
EXTENDS Journal

\* BEGIN TRACES
TraceNames == <<
  "no crash",
  "planned [2:after-effect] fired [2:after-effect]",
  "planned [3:after-intent] fired [3:after-intent]",
  "planned [4:after-intent] fired [4:after-intent]"
>>
TraceResults == {"r6165e73e", "r78fa2886", "r84ecb208", "rbb84808e"}
Traces == <<
  <<
    [ev |-> "Start", seq |-> 0, res |-> "none"],
    [ev |-> "JournalIntent", seq |-> 1, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalOutcome", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalIntent", seq |-> 2, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "JournalOutcome", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "JournalIntent", seq |-> 3, res |-> "none"],
    [ev |-> "Parked", seq |-> 3, res |-> "none"],
    [ev |-> "SovereignAnswer", seq |-> 3, res |-> "r84ecb208"],
    [ev |-> "Resume", seq |-> 0, res |-> "none"],
    [ev |-> "JournalReplay", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalReplay", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "JournalReplay", seq |-> 3, res |-> "r84ecb208"],
    [ev |-> "JournalIntent", seq |-> 4, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 4, res |-> "r78fa2886"],
    [ev |-> "JournalOutcome", seq |-> 4, res |-> "r78fa2886"],
    [ev |-> "JournalIntent", seq |-> 5, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 5, res |-> "r6165e73e"],
    [ev |-> "JournalOutcome", seq |-> 5, res |-> "r6165e73e"],
    [ev |-> "ScriptDone", seq |-> 0, res |-> "none"]
  >>,
  <<
    [ev |-> "Start", seq |-> 0, res |-> "none"],
    [ev |-> "JournalIntent", seq |-> 1, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalOutcome", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalIntent", seq |-> 2, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "Crash", seq |-> 0, res |-> "none"],
    [ev |-> "Resume", seq |-> 0, res |-> "none"],
    [ev |-> "JournalReplay", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalInterrupted", seq |-> 2, res |-> "none"],
    [ev |-> "JournalIntent", seq |-> 3, res |-> "none"],
    [ev |-> "Parked", seq |-> 3, res |-> "none"],
    [ev |-> "SovereignAnswer", seq |-> 3, res |-> "r84ecb208"],
    [ev |-> "Resume", seq |-> 0, res |-> "none"],
    [ev |-> "JournalReplay", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalReplay", seq |-> 2, res |-> "interrupted"],
    [ev |-> "JournalReplay", seq |-> 3, res |-> "r84ecb208"],
    [ev |-> "JournalIntent", seq |-> 4, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 4, res |-> "r78fa2886"],
    [ev |-> "JournalOutcome", seq |-> 4, res |-> "r78fa2886"],
    [ev |-> "JournalIntent", seq |-> 5, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 5, res |-> "r6165e73e"],
    [ev |-> "JournalOutcome", seq |-> 5, res |-> "r6165e73e"],
    [ev |-> "ScriptDone", seq |-> 0, res |-> "none"]
  >>,
  <<
    [ev |-> "Start", seq |-> 0, res |-> "none"],
    [ev |-> "JournalIntent", seq |-> 1, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalOutcome", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalIntent", seq |-> 2, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "JournalOutcome", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "JournalIntent", seq |-> 3, res |-> "none"],
    [ev |-> "Crash", seq |-> 0, res |-> "none"],
    [ev |-> "SovereignAnswer", seq |-> 3, res |-> "r84ecb208"],
    [ev |-> "Resume", seq |-> 0, res |-> "none"],
    [ev |-> "JournalReplay", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalReplay", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "JournalReplay", seq |-> 3, res |-> "r84ecb208"],
    [ev |-> "JournalIntent", seq |-> 4, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 4, res |-> "r78fa2886"],
    [ev |-> "JournalOutcome", seq |-> 4, res |-> "r78fa2886"],
    [ev |-> "JournalIntent", seq |-> 5, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 5, res |-> "r6165e73e"],
    [ev |-> "JournalOutcome", seq |-> 5, res |-> "r6165e73e"],
    [ev |-> "ScriptDone", seq |-> 0, res |-> "none"]
  >>,
  <<
    [ev |-> "Start", seq |-> 0, res |-> "none"],
    [ev |-> "JournalIntent", seq |-> 1, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalOutcome", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalIntent", seq |-> 2, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "JournalOutcome", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "JournalIntent", seq |-> 3, res |-> "none"],
    [ev |-> "Parked", seq |-> 3, res |-> "none"],
    [ev |-> "SovereignAnswer", seq |-> 3, res |-> "r84ecb208"],
    [ev |-> "Resume", seq |-> 0, res |-> "none"],
    [ev |-> "JournalReplay", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalReplay", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "JournalReplay", seq |-> 3, res |-> "r84ecb208"],
    [ev |-> "JournalIntent", seq |-> 4, res |-> "none"],
    [ev |-> "Crash", seq |-> 0, res |-> "none"],
    [ev |-> "Resume", seq |-> 0, res |-> "none"],
    [ev |-> "JournalReplay", seq |-> 1, res |-> "rbb84808e"],
    [ev |-> "JournalReplay", seq |-> 2, res |-> "r6165e73e"],
    [ev |-> "JournalReplay", seq |-> 3, res |-> "r84ecb208"],
    [ev |-> "JournalEffect", seq |-> 4, res |-> "r78fa2886"],
    [ev |-> "JournalOutcome", seq |-> 4, res |-> "r78fa2886"],
    [ev |-> "JournalIntent", seq |-> 5, res |-> "none"],
    [ev |-> "JournalEffect", seq |-> 5, res |-> "r6165e73e"],
    [ev |-> "JournalOutcome", seq |-> 5, res |-> "r6165e73e"],
    [ev |-> "ScriptDone", seq |-> 0, res |-> "none"]
  >>
>>
\* END TRACES

VARIABLES t, l   \* which trace, and the position of its next event

(* One observed event as one spec step. Engine events that the spec folds  *)
(* into another action (Parked into JournalIntent of a park call) stutter, *)
(* as does a process dying while its execution is already parked.          *)
Match(e) ==
  CASE e.ev = "Start"              -> (l = 1 /\ UNCHANGED vars)
    [] e.ev = "Resume"             -> Resume
    [] e.ev = "JournalIntent"      -> JournalIntent(e.seq)
    [] e.ev = "JournalEffect"      -> JournalEffect(e.seq, e.res)
    [] e.ev = "JournalOutcome"     -> (inflight = <<e.seq, e.res>> /\ JournalOutcome)
    [] e.ev = "JournalReplay"      -> (journal[e.seq].res = e.res /\ JournalReplay(e.seq))
    [] e.ev = "JournalInterrupted" -> JournalInterrupted(e.seq)
    [] e.ev = "Parked"             -> (status = "parked" /\ pc = e.seq /\ UNCHANGED vars)
    [] e.ev = "SovereignAnswer"    -> (SovereignAnswer(e.res) /\ journal'[e.seq].res = e.res)
    [] e.ev = "Crash"              -> IF status = "parked" THEN UNCHANGED vars ELSE Crash
    [] e.ev = "ScriptDone"         -> ScriptDone
    [] OTHER                       -> FALSE

TraceInit == Init /\ t \in DOMAIN Traces /\ l = 1

TraceNext ==
  \/ /\ l \in DOMAIN Traces[t]
     /\ Match(Traces[t][l])
     /\ l' = l + 1
     /\ UNCHANGED t
  \/ /\ l = Len(Traces[t]) + 1     \* the whole trace matched
     /\ UNCHANGED <<vars, t, l>>

\* A fully matched trace leaves the execution done.
TraceEndsDone == l = Len(Traces[t]) + 1 => status = "done"
=============================================================================
