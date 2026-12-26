----------------------------- MODULE AgentLoop -----------------------------
(***************************************************************************)
(* theseus-agent's general-purpose agent loop.                             *)
(*                                                                         *)
(* Specifies the provider-independent safety of the loop:                  *)
(*  - each tool call gets exactly one result, in call order, right after   *)
(*    it                                                                   *)
(*  - the transcript is append-only (plank principle)                      *)
(*  - an LLM request goes out only when no tool call is unresolved         *)
(*  - after an abort no answer is taken and no new tool starts             *)
(*  - what the model had said of an answer that never finished is kept     *)
(*    beside the loop's end, never in the transcript: nobody can take it   *)
(*    for an answer, and it is not lost to who was reading it              *)
(*  - a script can end the loop (Conclude); every call still gets a result *)
(*  - steering/follow-up messages are never lost (consumed or returned),   *)
(*    and the loop does not end with an answer or a report while one waits *)
(*    that it can still act on. Who hears which: Words.tla                 *)
(*  - the loop goes on until the model finishes, the user stops it or the  *)
(*    provider fails. Nothing else ends it but a limit that the user set:  *)
(*     - on its turns (`limit`). With one it always ends, also when the    *)
(*       model never would                                                 *)
(*     - on spending (tokens, money; shared with every other run). That    *)
(*       can run out at any request step, and the loop ends there without  *)
(*       asking                                                            *)
(*  - a loop may go on from the transcript of one that such a limit ended  *)
(*    (`trunk`). It counts its own turns only                              *)
(*                                                                         *)
(* Without a limit nothing in the loop makes it end, and the spec does not *)
(* pretend so: that a model finishes some day (Steps) is assumed of the    *)
(* environment, and Terminates holds without a limit only by that.         *)
(*                                                                         *)
(* Action names match Rust event names 1:1 (basis of trace validation).    *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS NoLimit,    \* the user set no limit on turns
          Limits,     \* the limits to check with, NoLimit among them
          Steps,      \* environment: with no limit, a model finishes after at most as many answers
          MaxCalls,   \* max tool calls in one assistant message
          MaxSteers   \* steering messages the user can inject

VARIABLES limit,       \* the most LLM requests this loop may make, or NoLimit
          trunk,       \* how many entries of the transcript another loop wrote
          phase,       \* "idle" | "requesting" | "executing" | "done"
          transcript,  \* append-only message sequence
          base, k,     \* tool call id range of the current batch: base .. base+k-1
          running,     \* tool call ids running
          finished,    \* ids that finished but are not yet committed to the transcript
          steerQ,      \* steering messages waiting
          steersUsed,  \* steering messages injected so far
          consumed,    \* steering messages that entered the transcript
          returned,    \* messages returned to the caller when the loop ends
          turns,       \* LLM requests of this loop so far
          aborted,     \* abort signal
          nextId,      \* next tool call id
          stopReason,  \* "none" | "stop" | "concluded" | "turns" | "spend" | "error" | "aborted"
          cut          \* the end keeps the words of an answer that never finished

set == <<limit, trunk>>
vars == <<limit, trunk, phase, transcript, base, k, running, finished, steerQ, steersUsed,
          consumed, returned, turns, aborted, nextId, stopReason, cut>>

Msg(kind, id, calls) == [kind |-> kind, id |-> id, calls |-> calls]
SteerMsg == Msg("steer", 0, {})

\* What a loop that a limit ended left behind, for one that goes on from there
Earlier == <<Msg("user", 0, {}), Msg("assistant", 0, {1}), Msg("result", 1, {})>>

OutOfTurns == limit # NoLimit /\ turns = limit
\* The model may answer with calls once more. Under a limit it may do so for ever
GoesOn == limit # NoLimit \/ turns < Steps

Pending == IF phase = "executing" THEN base..(base + k - 1) ELSE {}
Results == [j \in 1..k |-> Msg("result", base + j - 1, {})]

\* When the loop ends, leftover steering messages are not dropped: they go back to the caller.
Finish(reason) ==
    /\ phase' = "done"
    /\ stopReason' = reason
    /\ returned' = returned + steerQ
    /\ steerQ' = 0

---------------------------------------------------------------------------
Init ==
    /\ limit \in Limits
    /\ phase = "idle"
    /\ transcript \in {<<>>, Earlier}
    /\ trunk = Len(transcript)
    /\ base = 1 /\ k = 0
    /\ running = {} /\ finished = {}
    /\ steerQ = 0 /\ steersUsed = 0 /\ consumed = 0 /\ returned = 0
    /\ turns = 0
    /\ aborted = FALSE
    /\ nextId = IF trunk = 0 THEN 1 ELSE 2
    /\ stopReason = "none"
    /\ cut = FALSE

\* AgentStart: start the loop with the user prompt, after what it goes on from
AgentStart ==
    /\ phase = "idle"
    /\ phase' = "requesting"
    /\ transcript' = Append(transcript, Msg("user", 0, {}))
    /\ UNCHANGED <<base, k, running, finished, steerQ, steersUsed, consumed,
                   returned, turns, aborted, nextId, stopReason, cut>>

\* MessageEnd(assistant) + n tool calls
RespondWithTools(n) ==
    /\ phase = "requesting" /\ ~aborted /\ ~OutOfTurns /\ GoesOn
    /\ transcript' = Append(transcript, Msg("assistant", 0, nextId..(nextId + n - 1)))
    /\ turns' = turns + 1
    /\ phase' = "executing"
    /\ base' = nextId /\ k' = n /\ nextId' = nextId + n
    /\ UNCHANGED <<running, finished, steerQ, steersUsed, consumed, returned,
                   aborted, stopReason, cut>>

\* MessageEnd(assistant), no tool calls, no follow-up waiting -> AgentEnd
RespondFinal ==
    /\ phase = "requesting" /\ ~aborted /\ ~OutOfTurns
    /\ steerQ = 0
    /\ transcript' = Append(transcript, Msg("assistant", 0, {}))
    /\ turns' = turns + 1
    /\ Finish("stop")
    /\ UNCHANGED <<base, k, running, finished, steersUsed, consumed, aborted, nextId, cut>>

\* All that waits is taken in at once, as one message
Take == steerQ' = 0 /\ consumed' = consumed + steerQ

\* Before the model is asked, the loop takes in what waits. More may come while the model answers
Hear ==
    /\ phase = "requesting" /\ ~aborted /\ ~OutOfTurns
    /\ steerQ > 0
    /\ transcript' = Append(transcript, SteerMsg)
    /\ Take
    /\ UNCHANGED <<phase, base, k, running, finished, steersUsed, returned,
                   turns, aborted, nextId, stopReason, cut>>

\* MessageEnd(assistant), no tool calls, follow-up waiting -> next turn
RespondFinalFollowUp ==
    /\ phase = "requesting" /\ ~aborted /\ ~OutOfTurns
    /\ steerQ > 0
    /\ transcript' = Append(Append(transcript, Msg("assistant", 0, {})), SteerMsg)
    /\ turns' = turns + 1
    /\ Take
    /\ UNCHANGED <<phase, base, k, running, finished, steersUsed, returned,
                   aborted, nextId, stopReason, cut>>

\* A provider error is a value, not an exception: the loop ends at the request step. The provider
\* may have sent part of an answer before it failed; that part is kept with the end
ProviderError ==
    /\ phase = "requesting" /\ ~aborted
    /\ Finish("error")
    /\ cut' \in BOOLEAN
    /\ UNCHANGED <<transcript, base, k, running, finished, steersUsed, consumed,
                   turns, aborted, nextId>>

\* The loop took all the turns that the user allows
TurnsExhausted ==
    /\ phase = "requesting" /\ ~aborted /\ OutOfTurns
    /\ Finish("turns")
    /\ UNCHANGED <<transcript, base, k, running, finished, steersUsed, consumed,
                   turns, aborted, nextId, cut>>

\* A spend budget ran out (a day's, a Task's or a run's tokens or money). What other runs spend
\* counts too, so for the loop it is the environment's, like a provider error: the meter says so
\* at the request step, and the loop ends there instead of asking the model
SpendExhausted ==
    /\ phase = "requesting" /\ ~aborted
    /\ Finish("spend")
    /\ UNCHANGED <<transcript, base, k, running, finished, steersUsed, consumed,
                   turns, aborted, nextId, cut>>

\* ToolExecutionStart(i): parallel execution, in any order
ToolExecutionStart(i) ==
    /\ phase = "executing" /\ ~aborted
    /\ i \in Pending \ (running \cup finished)
    /\ running' = running \cup {i}
    /\ UNCHANGED <<phase, transcript, base, k, finished, steerQ, steersUsed,
                   consumed, returned, turns, aborted, nextId, stopReason, cut>>

\* ToolExecutionEnd(i): completes in any order (after an abort it still ends, by cooperative cancellation)
ToolExecutionEnd(i) ==
    /\ i \in running
    /\ running' = running \ {i}
    /\ finished' = finished \cup {i}
    /\ UNCHANGED <<phase, transcript, base, k, steerQ, steersUsed, consumed,
                   returned, turns, aborted, nextId, stopReason, cut>>

\* TurnEnd: commit all results at once in call order
CommitResults ==
    /\ phase = "executing" /\ ~aborted
    /\ finished = Pending
    /\ transcript' = transcript \o Results
    /\ finished' = {} /\ k' = 0
    /\ phase' = "requesting"
    /\ UNCHANGED <<base, running, steerQ, steersUsed, consumed, returned, turns, aborted,
                   nextId, stopReason, cut>>

\* TurnEnd that ends the loop: a script ended it (StopReason::Concluded). The calls up to it have
\* ended, the calls after it never started; every call still gets its result, in call order.
Concludes ==
    /\ phase = "executing" /\ ~aborted /\ running = {}
    /\ \E j \in 1..k : finished = base..(base + j - 1)
    /\ finished' = {} /\ k' = 0
Ends ==
    /\ transcript' = transcript \o Results
    /\ Finish("concluded")
    /\ UNCHANGED <<base, running, steersUsed, consumed, turns, aborted, nextId, cut>>
Conclude == Concludes /\ (steerQ = 0 \/ OutOfTurns) /\ Ends

\* A message waits and there is a turn left to act on it: the loop hears it instead of ending
ConcludeFollowUp ==
    /\ Concludes /\ steerQ > 0 /\ ~OutOfTurns
    /\ transcript' = Append(transcript \o Results, SteerMsg)
    /\ Take
    /\ phase' = "requesting"
    /\ UNCHANGED <<base, running, steersUsed, returned, turns, aborted, nextId, stopReason, cut>>

\* Environment: a spend budget has run out, so no model could be asked about what waits. The report
\* counts, and the message goes back
ConcludeSpent == Concludes /\ Ends

\* Environment: the user speaks to a run in progress
Steer ==
    /\ phase \in {"requesting", "executing"} /\ ~aborted
    /\ steersUsed < MaxSteers
    /\ steerQ' = steerQ + 1 /\ steersUsed' = steersUsed + 1
    /\ UNCHANGED <<phase, transcript, base, k, running, finished, consumed,
                   returned, turns, aborted, nextId, stopReason, cut>>

\* Environment: abort signal (CancellationToken)
Abort ==
    /\ phase \in {"requesting", "executing"} /\ ~aborted
    /\ aborted' = TRUE
    /\ UNCHANGED <<phase, transcript, base, k, running, finished, steerQ,
                   steersUsed, consumed, returned, turns, nextId, stopReason, cut>>

\* Abort cleanup: once every running tool has ended, fill every unresolved call with a result (real or aborted).
\* An answer the abort cut short is not taken, even one sent in full; its words are kept with the end
AbortSettle ==
    /\ aborted /\ phase # "done" /\ running = {}
    /\ transcript' = IF phase = "executing" THEN transcript \o Results ELSE transcript
    /\ finished' = {} /\ k' = 0
    /\ Finish("aborted")
    /\ cut' \in IF phase = "requesting" THEN BOOLEAN ELSE {FALSE}
    /\ UNCHANGED <<base, running, steersUsed, consumed, turns, aborted, nextId>>

System ==
    \/ AgentStart
    \/ \E n \in 1..MaxCalls : RespondWithTools(n)
    \/ Hear \/ RespondFinal \/ RespondFinalFollowUp
    \/ TurnsExhausted
    \/ \E i \in Pending : ToolExecutionStart(i)
    \/ \E i \in running : ToolExecutionEnd(i)
    \/ CommitResults \/ Conclude \/ ConcludeFollowUp
    \/ AbortSettle

Environment == Steer \/ Abort \/ ProviderError \/ SpendExhausted \/ ConcludeSpent

\* Terminal states are intended stopping points (any other stop is caught as a deadlock)
Terminated == phase = "done" /\ UNCHANGED vars

Next == (System \/ Environment \/ Terminated) /\ UNCHANGED set

Spec == Init /\ [][Next]_vars /\ WF_vars(System /\ UNCHANGED set)

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ phase \in {"idle", "requesting", "executing", "done"}
    /\ stopReason \in {"none", "stop", "concluded", "turns", "spend", "error", "aborted"}
    /\ running \subseteq Pending /\ finished \subseteq Pending
    /\ running \cap finished = {}
    /\ turns \in Nat
    /\ cut \in BOOLEAN

CallIds == UNION {transcript[i].calls : i \in 1..Len(transcript)}
ResultIdx(id) == {i \in 1..Len(transcript) :
                    transcript[i].kind = "result" /\ transcript[i].id = id}
MinOf(S) == CHOOSE m \in S : \A x \in S : m <= x

\* At most one result per tool call
AtMostOnce == \A id \in CallIds : Cardinality(ResultIdx(id)) <= 1

\* In any state that may send an LLM request (or the end state), every call has a result
PairedBeforeRequest ==
    phase \in {"requesting", "done"} =>
        \A id \in CallIds : Cardinality(ResultIdx(id)) = 1

\* Results come right after the assistant message, in call order (required by every provider)
AdjacentOrdered ==
    \A i \in 1..Len(transcript) :
        LET c == transcript[i].calls IN
        (transcript[i].kind = "assistant" /\ c # {}
           /\ i + Cardinality(c) <= Len(transcript))
          => \A j \in 1..Cardinality(c) :
               /\ transcript[i + j].kind = "result"
               /\ transcript[i + j].id = MinOf(c) + j - 1

\* Conservation of steering messages
NoLostMessages == steersUsed = consumed + returned + steerQ

DoneIsClean == phase = "done" => (running = {} /\ steerQ = 0 /\ stopReason # "none")

\* Words of an unfinished answer are kept only by an end that says there was no answer
CutIsNoAnswer == cut => (phase = "done" /\ stopReason \in {"error", "aborted"})

\* What the model answered to this loop, as the transcript has it
Own == Cardinality({i \in (trunk + 1)..Len(transcript) : transcript[i].kind = "assistant"})

\* A limit on turns ends a loop only when the user set one, after exactly as many turns of its own
OnlyTheirLimit == stopReason = "turns" => limit # NoLimit /\ Own = limit

\* and no loop makes more
LimitHolds == limit # NoLimit => Own <= limit

Invariants == TypeOK /\ AtMostOnce /\ PairedBeforeRequest /\ AdjacentOrdered
              /\ NoLostMessages /\ DoneIsClean /\ CutIsNoAnswer /\ OnlyTheirLimit /\ LimitHolds

\* The transcript is append-only (plank principle)
AppendOnly ==
    [][ /\ Len(transcript) <= Len(transcript')
        /\ SubSeq(transcript', 1, Len(transcript)) = transcript ]_vars

\* No new tool starts after an abort
NoStartAfterAbort == [][aborted => running' \subseteq running]_vars

\* After an abort no answer is taken
NoAnswerAfterAbort ==
    [][aborted => \A i \in (Len(transcript) + 1)..Len(transcript') :
                    transcript'[i].kind # "assistant"]_vars

\* Keeping the words of an unfinished answer puts nothing in the transcript
CutStaysOut == [][cut' # cut => transcript' = transcript]_vars

\* Once started the loop always ends: under a limit by itself, without one because the model finishes
Terminates == (phase # "idle") ~> (phase = "done")

=============================================================================
