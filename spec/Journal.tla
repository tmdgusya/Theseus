------------------------------ MODULE Journal ------------------------------
(***************************************************************************)
(* Durable execution in code mode: journal replay semantics.               *)
(*                                                                         *)
(* One script written by the model issues host calls Prog[1..N] in         *)
(* order. Every call goes through "commit intent → effect → commit         *)
(* result". The process can die at any time, and resuming reruns the       *)
(* same script from the start. A call whose result is in the journal is    *)
(* not run again; the recorded result is returned.                         *)
(*                                                                         *)
(* Call kinds (the effect grade on a host function declaration)            *)
(*   "pure"  read. May be rerun if interrupted                             *)
(*   "safe"  idempotent effect. May be rerun if interrupted                *)
(*   "once"  non-idempotent external effect. If interrupted it is not      *)
(*           rerun; Interrupted is thrown to the script (the model         *)
(*           decides what to do)                                           *)
(*   "park"  waits for the sovereign's (the user's) answer. Execution      *)
(*           stops, and once the answer is committed to the journal it     *)
(*           resumes by replay                                             *)
(*                                                                         *)
(* Action names = Rust event names (JournalIntent, JournalEffect, ...).    *)
(* Charter Article 4 (provenance), Article 5 (Candor), Article 6           *)
(* (Restraint: intent first), Article 1 (Sovereignty).                     *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxCrashes, Results

Prog == <<"pure", "once", "park", "safe", "once">>
N    == Len(Prog)
Idx  == 1..N
INTERRUPTED == "interrupted"
NONE == "none"
IDLE == <<0, NONE>>   \* no inflight

VARIABLES
  status,     \* "running" | "down" | "parked" | "done"
  pc,         \* number of the next call the script issues in this pass (N+1 means done)
  journal,    \* durable: i -> [st |-> "none"|"intent"|"done", res |-> result]
  effects,    \* count of external effects that actually happened (history variable for observation)
  inflight,   \* [i, r] whose effect happened in this pass but whose result is not yet committed
  mine,       \* calls whose intent this process committed in this pass
  observed,   \* results the script received in this pass
  crashes

vars == <<status, pc, journal, effects, inflight, mine, observed, crashes>>

Entry == [st : {"none", "intent", "done"}, res : Results \cup {INTERRUPTED, NONE}]

TypeOK ==
  /\ status \in {"running", "down", "parked", "done"}
  /\ pc \in 1..(N + 1)
  /\ journal \in [Idx -> Entry]
  /\ effects \in [Idx -> Nat]
  /\ inflight \in (Idx \X Results) \cup {IDLE}
  /\ mine \subseteq Idx
  /\ observed \in [Idx -> Results \cup {INTERRUPTED, NONE}]
  /\ crashes \in 0..MaxCrashes

Init ==
  /\ status = "running"
  /\ pc = 1
  /\ journal = [i \in Idx |-> [st |-> "none", res |-> NONE]]
  /\ effects = [i \in Idx |-> 0]
  /\ inflight = IDLE
  /\ mine = {}
  /\ observed = [i \in Idx |-> NONE]
  /\ crashes = 0

Running(i) == status = "running" /\ pc = i /\ inflight = IDLE

(* The script issues a call it has not seen: commit the intent before the effect *)
JournalIntent(i) ==
  /\ Running(i)
  /\ journal[i].st = "none"
  /\ journal' = [journal EXCEPT ![i].st = "intent"]
  /\ mine' = mine \cup {i}
  /\ IF Prog[i] = "park"
       THEN status' = "parked"     \* raise a Petition and stop execution
       ELSE UNCHANGED status
  /\ UNCHANGED <<pc, effects, inflight, observed, crashes>>

(* Perform the effect, only if the intent is from this pass or the kind is safe to rerun *)
CanPerform(i) ==
  /\ journal[i].st = "intent"
  /\ Prog[i] /= "park"
  /\ (i \in mine \/ Prog[i] \in {"pure", "safe"})

JournalEffect(i, r) ==
  /\ Running(i)
  /\ CanPerform(i)
  /\ inflight' = <<i, r>>
  /\ effects' = [effects EXCEPT ![i] = @ + 1]
  /\ mine' = mine \cup {i}
  /\ UNCHANGED <<status, pc, journal, observed, crashes>>

(* Commit the result and return it to the script *)
JournalOutcome ==
  /\ status = "running"
  /\ inflight /= IDLE
  /\ LET i == inflight[1]
         r == inflight[2]
     IN /\ journal' = [journal EXCEPT ![i] = [st |-> "done", res |-> r]]
        /\ observed' = [observed EXCEPT ![i] = r]
        /\ pc' = i + 1
  /\ inflight' = IDLE
  /\ UNCHANGED <<status, effects, mine, crashes>>

(* Replay: a call that already has a result is not run; the record is returned *)
JournalReplay(i) ==
  /\ Running(i)
  /\ journal[i].st = "done"
  /\ observed' = [observed EXCEPT ![i] = journal[i].res]
  /\ pc' = i + 1
  /\ UNCHANGED <<status, journal, effects, inflight, mine, crashes>>

(* A "once" intent from an earlier pass was left without a result: do not redo it, report the interruption *)
JournalInterrupted(i) ==
  /\ Running(i)
  /\ journal[i].st = "intent"
  /\ Prog[i] = "once"
  /\ i \notin mine
  /\ journal' = [journal EXCEPT ![i] = [st |-> "done", res |-> INTERRUPTED]]
  /\ observed' = [observed EXCEPT ![i] = INTERRUPTED]
  /\ pc' = i + 1
  /\ UNCHANGED <<status, effects, inflight, mine, crashes>>

(* The sovereign answers: once the answer is committed to the journal, execution can resume *)
SovereignAnswer(r) ==
  /\ status = "parked"
  /\ \E i \in Idx : /\ Prog[i] = "park" /\ journal[i].st = "intent"
                    /\ journal' = [journal EXCEPT ![i] = [st |-> "done", res |-> r]]
  /\ status' = "down"
  /\ UNCHANGED <<pc, effects, inflight, mine, observed, crashes>>

(* The process dies: only the journal and the real effects remain *)
Crash ==
  /\ status = "running"
  /\ crashes < MaxCrashes
  /\ status' = "down"
  /\ crashes' = crashes + 1
  /\ inflight' = IDLE
  /\ mine' = {}
  /\ observed' = [i \in Idx |-> NONE]
  /\ pc' = 1
  /\ UNCHANGED <<journal, effects>>

(* Resume: rerun the same script from the start *)
Resume ==
  /\ status = "down"
  /\ status' = "running"
  /\ pc' = 1
  /\ observed' = [i \in Idx |-> NONE]
  /\ mine' = {}
  /\ UNCHANGED <<journal, effects, inflight, crashes>>

ScriptDone ==
  /\ status = "running" /\ pc = N + 1 /\ inflight = IDLE
  /\ status' = "done"
  /\ UNCHANGED <<pc, journal, effects, inflight, mine, observed, crashes>>

Terminated == status = "done" /\ UNCHANGED vars

Progress ==
  \/ \E i \in Idx : JournalIntent(i) \/ JournalReplay(i) \/ JournalInterrupted(i)
                    \/ \E r \in Results : JournalEffect(i, r)
  \/ JournalOutcome \/ Resume \/ ScriptDone

Next ==
  \/ Progress
  \/ \E r \in Results : SovereignAnswer(r)
  \/ Crash
  \/ Terminated

Spec == Init /\ [][Next]_vars /\ WF_vars(Progress)
             /\ WF_vars(\E r \in Results : SovereignAnswer(r))

-----------------------------------------------------------------------------
(* Safety *)

\* A non-idempotent external effect happens at most once, however many crashes occur
OnceAtMostOnce == \A i \in Idx : Prog[i] = "once" => effects[i] <= 1

\* The intent is recorded before the effect (Article 6: intent always goes to the Ledger first)
IntentBeforeEffect == \A i \in Idx : effects[i] > 0 => journal[i].st /= "none"

\* Results the script receives match the journal: replay shows the same world
ReplayConsistent ==
  \A i \in Idx : (observed[i] /= NONE /\ journal[i].st = "done")
                   => observed[i] = journal[i].res

\* A call that is safe to rerun never sees an interruption
RetryableNeverInterrupted ==
  \A i \in Idx : Prog[i] \in {"pure", "safe"} => journal[i].res /= INTERRUPTED

\* The sovereign's answer comes from a human: it is never produced by an effect (Article 1)
ParkHasNoEffect == \A i \in Idx : Prog[i] = "park" => effects[i] = 0

\* When done, every call has a result (Article 5: every outcome is reported)
DoneIsComplete == status = "done" => \A i \in Idx : journal[i].st = "done"

\* A committed result never changes (plank principle: append-only)
JournalAppendOnly ==
  [][\A i \in Idx : journal[i].st = "done" => journal'[i] = journal[i]]_vars

(* Liveness *)
Terminates == <>(status = "done")
=============================================================================
