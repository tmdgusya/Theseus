--------------------------- MODULE AgentLoopTrace ---------------------------
(***************************************************************************)
(* Trace validation for AgentLoop: every run of the real loop must be a    *)
(* behavior of the spec.                                                   *)
(*                                                                         *)
(* Traces holds observed loop events, one sequence per scenario, written   *)
(* by crates/theseus/tests/loop_trace.rs (export_loop_traces): runs of the *)
(* `theseus` binary on canned model turns, crashed after each loop event   *)
(* and resumed, and runs of theseus-loop's Agent that steer and abort,     *)
(* which the binary never does. Durable[t] is the transcript the run's     *)
(* ledger held at the end. TraceLimits[t] is the limit on turns it was     *)
(* given, and TraceTrunks[t] how many entries of its transcript a loop     *)
(* before it wrote. Call ids are numbered as AgentLoop numbers             *)
(* them, in the order the transcript names them; steering shows as "user". *)
(*                                                                         *)
(* A MessageEnd of the first entry of a commit is the AgentLoop action     *)
(* that appends the commit; the MessageEnds after it must show what that   *)
(* action appended. The other events commit nothing and must find the     *)
(* spec in a state that allows them (a request only with every call        *)
(* answered and turns left, a tool start only of a pending call before an  *)
(* abort, ...). An event the spec does not allow leaves no successor: TLC  *)
(* reports a deadlock and prints the trace and position. The spec's        *)
(* transcript must stay a prefix of Durable[t], and a fully matched trace  *)
(* must end where the ledger did.                                          *)
(*                                                                         *)
(* AgentLoop knows one process that runs to its end. The implementation    *)
(* has several, so one step here is not an AgentLoop action but the        *)
(* implementation's behavior in the spec's terms:                          *)
(*  - ProcessEnd: the process dies (Crash) or exits while a call waits on  *)
(*    the sovereign (AgentEnd "suspended"). Only the transcript survives;  *)
(*    the next process runs the calls without results again. It stays out  *)
(*    of AgentLoop, whose NoLostMessages and Terminates hold for one       *)
(*    process: a process that dies loses the steering it held, and one     *)
(*    that keeps dying never ends the loop.                                *)
(*                                                                         *)
(* The block below keeps a few recorded traces so spec/check.sh validates  *)
(* them on every run. spec/loop-trace-check.sh replaces it with every      *)
(* scenario of a fresh run. To refresh the block, run the exporter with    *)
(* THESEUS_TRACE_SET=sample.                                               *)
(***************************************************************************)
EXTENDS AgentLoop

\* BEGIN TRACES
TraceNames == <<
  "a petition after a finished call of the same message",
  "a report before the last call",
  "three calls: thrown, fine, malformed; crash after MessageEnd:3 of process 0",
  "in process: steer while a call runs",
  "in process: abort while a call runs",
  "in process: no limit: the model finishes when it wants",
  "in process: a loop goes on from one that a limit ended, and takes its own turns"
>>
TraceLimits == <<NoLimit, NoLimit, NoLimit, NoLimit, NoLimit, NoLimit, 2>>
TraceTrunks == <<0, 0, 0, 0, 0, 0, 3>>
Durable == <<
  [end |-> "concluded", msgs |-> <<[kind |-> "user", id |-> 0, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {1, 2}], [kind |-> "result", id |-> 1, calls |-> {}], [kind |-> "result", id |-> 2, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {3}], [kind |-> "result", id |-> 3, calls |-> {}]>>],
  [end |-> "concluded", msgs |-> <<[kind |-> "user", id |-> 0, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {1, 2}], [kind |-> "result", id |-> 1, calls |-> {}], [kind |-> "result", id |-> 2, calls |-> {}]>>],
  [end |-> "concluded", msgs |-> <<[kind |-> "user", id |-> 0, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {1, 2, 3}], [kind |-> "result", id |-> 1, calls |-> {}], [kind |-> "result", id |-> 2, calls |-> {}], [kind |-> "result", id |-> 3, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {4}], [kind |-> "result", id |-> 4, calls |-> {}]>>],
  [end |-> "stop", msgs |-> <<[kind |-> "user", id |-> 0, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {1, 2}], [kind |-> "result", id |-> 1, calls |-> {}], [kind |-> "result", id |-> 2, calls |-> {}], [kind |-> "user", id |-> 0, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {}]>>],
  [end |-> "aborted", msgs |-> <<[kind |-> "user", id |-> 0, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {1, 2}], [kind |-> "result", id |-> 1, calls |-> {}], [kind |-> "result", id |-> 2, calls |-> {}]>>],
  [end |-> "stop", msgs |-> <<[kind |-> "user", id |-> 0, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {1}], [kind |-> "result", id |-> 1, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {2}], [kind |-> "result", id |-> 2, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {3}], [kind |-> "result", id |-> 3, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {4}], [kind |-> "result", id |-> 4, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {5}], [kind |-> "result", id |-> 5, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {}]>>],
  [end |-> "turns", msgs |-> <<[kind |-> "user", id |-> 0, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {1}], [kind |-> "result", id |-> 1, calls |-> {}], [kind |-> "user", id |-> 0, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {2}], [kind |-> "result", id |-> 2, calls |-> {}], [kind |-> "assistant", id |-> 0, calls |-> {3}], [kind |-> "result", id |-> 3, calls |-> {}]>>]
>>
Traces == <<
  <<
    [ev |-> "AgentStart", kind |-> "fresh", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "user", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {1, 2}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "AgentEnd", kind |-> "suspended", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "AgentStart", kind |-> "resumed", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {3}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "AgentEnd", kind |-> "concluded", id |-> 0, calls |-> {}, n |-> 0]
  >>,
  <<
    [ev |-> "AgentStart", kind |-> "fresh", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "user", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {1, 2}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "AgentEnd", kind |-> "concluded", id |-> 0, calls |-> {}, n |-> 0]
  >>,
  <<
    [ev |-> "AgentStart", kind |-> "fresh", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "user", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {1, 2, 3}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "Crash", kind |-> "", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "AgentStart", kind |-> "resumed", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {4}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 4, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 4, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 4, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "AgentEnd", kind |-> "concluded", id |-> 0, calls |-> {}, n |-> 0]
  >>,
  <<
    [ev |-> "AgentStart", kind |-> "fresh", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "user", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {1, 2}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "Steer", kind |-> "", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageEnd", kind |-> "user", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "AgentEnd", kind |-> "stop", id |-> 0, calls |-> {}, n |-> 0]
  >>,
  <<
    [ev |-> "AgentStart", kind |-> "fresh", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "user", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {1, 2}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "Abort", kind |-> "", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "AgentEnd", kind |-> "aborted", id |-> 0, calls |-> {}, n |-> 0]
  >>,
  <<
    [ev |-> "AgentStart", kind |-> "fresh", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "user", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {1}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 1, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {2}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 3],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 3],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {3}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 3],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 4],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 4],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {4}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 4, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 4, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 4, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 4],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 5],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 5],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {5}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 5, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 5, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 5, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 5],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 6],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 6],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 6],
    [ev |-> "AgentEnd", kind |-> "stop", id |-> 0, calls |-> {}, n |-> 0]
  >>,
  <<
    [ev |-> "AgentStart", kind |-> "fresh", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "user", id |-> 0, calls |-> {}, n |-> 0],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {2}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 2, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 1],
    [ev |-> "TurnStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "MessageStart", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "MessageEnd", kind |-> "assistant", id |-> 0, calls |-> {3}, n |-> 0],
    [ev |-> "ToolExecutionStart", kind |-> "", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "ToolExecutionEnd", kind |-> "", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "MessageEnd", kind |-> "result", id |-> 3, calls |-> {}, n |-> 0],
    [ev |-> "TurnEnd", kind |-> "", id |-> 0, calls |-> {}, n |-> 2],
    [ev |-> "AgentEnd", kind |-> "turns", id |-> 0, calls |-> {}, n |-> 0]
  >>
>>
\* END TRACES

VARIABLES t,     \* which trace
          l,     \* the position of its next event
          seen,  \* transcript entries its MessageEnds have shown
          live   \* a process is running the loop

D == Durable[t]

Proj(m) == [kind |-> IF m.kind = "steer" THEN "user" ELSE m.kind, id |-> m.id, calls |-> m.calls]
Shown(e) == [kind |-> e.kind, id |-> e.id, calls |-> e.calls]

\* The process stops and only the transcript survives. Steering it held goes back to the
\* caller when it exits, and is lost when it dies.
ProcessEnd(exits) ==
    /\ running' = {} /\ finished' = {} /\ aborted' = FALSE /\ steerQ' = 0
    /\ returned' = IF exits THEN returned + steerQ ELSE returned
    /\ UNCHANGED <<phase, transcript, base, k, steersUsed, consumed, turns, nextId, stopReason, cut>>

\* The event after the results of this turn shows a message heard in the same commit
HeardWithResults ==
    LET after == l + k IN
    after \in DOMAIN Traces[t] /\ Traces[t][after].ev = "MessageEnd" /\ Traces[t][after].kind = "user"

\* The action that appends a commit whose first entry e shows. Results end the loop by abort,
\* or by a script when the ledger ends with them; otherwise they are committed.
Commit(e) ==
  CASE e.kind = "user" -> AgentStart \/ Hear
    [] e.kind = "assistant" /\ e.calls = {} -> RespondFinal \/ RespondFinalFollowUp
    [] e.kind = "assistant" -> RespondWithTools(Cardinality(e.calls))
    [] e.kind = "result" /\ aborted -> AbortSettle
    [] e.kind = "result" /\ D.end = "concluded" /\ Len(D.msgs) = Len(transcript) + k ->
           Conclude \/ (steerQ > 0 /\ ~OutOfTurns /\ ConcludeSpent)
    [] e.kind = "result" /\ HeardWithResults -> ConcludeFollowUp
    [] e.kind = "result" -> CommitResults
    [] OTHER -> FALSE

Message(e) ==
    /\ IF seen < Len(transcript) THEN UNCHANGED vars ELSE Commit(e)
    /\ seen' = seen + 1
    /\ seen < Len(transcript')
    /\ Shown(e) = Proj(transcript'[seen + 1])

\* AgentEnd: the process exits. A suspended call is still running; otherwise the loop has ended,
\* or ends now if its end entry has no event of its own (a limit, abort before a request). The
\* loop records the end of either limit as a budget stop; here they are "turns" and "spend".
\* n is the steering the process handed back (each scenario that steers is one process).
AgentEnd(e) ==
    /\ IF e.kind = "suspended"
         THEN phase = "executing" /\ e.id \in running /\ ProcessEnd(TRUE)
         ELSE /\ CASE phase = "done" -> UNCHANGED vars
                   [] e.kind = "turns" -> TurnsExhausted
                   [] e.kind = "spend" -> SpendExhausted
                   [] e.kind = "aborted" -> phase = "requesting" /\ AbortSettle
                   [] OTHER -> FALSE
              /\ stopReason' = e.kind
    /\ returned' = e.n

\* TurnEnd of a turn whose request failed: the loop committed its end. Otherwise it closes the
\* turn just counted.
TurnEnd(e) ==
    IF phase = "requesting" /\ e.n = turns + 1
      THEN ProviderError \/ AbortSettle
      ELSE e.n = turns /\ UNCHANGED vars

Step(e) ==
  CASE e.ev = "AgentStart" ->
         /\ ~live /\ (e.kind = "resumed") = (phase # "idle")
         /\ live' = TRUE /\ UNCHANGED <<vars, seen>>
    [] e.ev = "TurnStart" ->
         /\ live
         /\ \/ phase = "requesting" /\ e.n = turns + 1
            \/ phase = "executing" /\ e.n = turns
         /\ UNCHANGED <<vars, seen, live>>
    [] e.ev = "MessageStart" ->
         \* nothing is asked while a message waits
         /\ live /\ phase = "requesting" /\ ~OutOfTurns /\ e.n = turns + 1 /\ steerQ = 0
         /\ UNCHANGED <<vars, seen, live>>
    [] e.ev = "MessageEnd"         -> live /\ Message(e) /\ UNCHANGED live
    [] e.ev = "ToolExecutionStart" -> live /\ ToolExecutionStart(e.id) /\ UNCHANGED <<seen, live>>
    [] e.ev = "ToolExecutionEnd"   -> live /\ ToolExecutionEnd(e.id) /\ UNCHANGED <<seen, live>>
    [] e.ev = "TurnEnd"            -> live /\ TurnEnd(e) /\ UNCHANGED <<seen, live>>
    [] e.ev = "AgentEnd"           -> live /\ AgentEnd(e) /\ live' = FALSE /\ UNCHANGED seen
    [] e.ev = "Steer"              -> live /\ Steer /\ UNCHANGED <<seen, live>>
    [] e.ev = "Abort"              -> live /\ Abort /\ UNCHANGED <<seen, live>>
    [] e.ev = "Crash"              -> ProcessEnd(FALSE) /\ seen' = Len(transcript) /\ live' = FALSE
    [] OTHER                       -> FALSE

TraceInit ==
    /\ Init /\ t \in DOMAIN Traces /\ l = 1 /\ live = FALSE
    /\ limit = TraceLimits[t] /\ trunk = TraceTrunks[t] /\ seen = trunk

TraceNext ==
  \/ /\ l \in DOMAIN Traces[t]
     /\ Step(Traces[t][l])
     /\ l' = l + 1
     /\ UNCHANGED <<t, set>>
  \/ /\ l = Len(Traces[t]) + 1     \* the whole trace matched
     /\ UNCHANGED <<vars, t, l, seen, live>>

\* What the spec has appended is what the ledger holds, as far as it goes.
DurablePrefix ==
    /\ Len(transcript) <= Len(D.msgs)
    /\ \A i \in 1..Len(transcript) : Proj(transcript[i]) = D.msgs[i]

\* A fully matched trace ends where the ledger did, every committed entry shown or crashed past.
TraceEndsAsLedger ==
    l = Len(Traces[t]) + 1 =>
      /\ ~live /\ phase = "done" /\ seen = Len(transcript)
      /\ Len(transcript) = Len(D.msgs) /\ stopReason = D.end
=============================================================================
