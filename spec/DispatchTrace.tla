--------------------------- MODULE DispatchTrace ---------------------------
(***************************************************************************)
(* Trace validation for Dispatch: every run of the real dispatcher must be *)
(* a behavior of the spec.                                                 *)
(*                                                                         *)
(* Traces holds observed crew events, one sequence per scenario, written   *)
(* by crates/theseus/tests/dispatch_trace.rs (export_dispatch_traces):     *)
(* `theseus dispatch` sending a parent Task's proposed children to crews   *)
(* on canned turns, the sovereign answering its gates between processes,  *)
(* the process crashed after each crew, loop and gate event and dispatched *)
(* again. Params[t] are trace t's constants (its Tasks and their           *)
(* dependencies, --max, --autonomy, ...): each trace is checked against    *)
(* its own instance of Dispatch. Durable[t] is what its ledger held at the *)
(* end.                                                                    *)
(*                                                                         *)
(* Each event is the Dispatch action of its name: TaskDecided (Answer when *)
(* the Task was asked), CrewStart, RunStart, RunEnd (the loop's AgentEnd), *)
(* CrewEnd, TaskSettled, Stop (`theseus stop`), Crash, Word (`theseus      *)
(* dispatch` typed again after one). It must find the                      *)
(* action enabled and leave what it reports: the decision, how the run     *)
(* ended, the status. A retry must retry the Task's latest run. A crew's   *)
(* count of crews at sea must be within the cap; it is taken before its    *)
(* event is written, so two crews setting out together may log their       *)
(* counts in either order. An event the spec does not allow leaves no      *)
(* successor: TLC reports a deadlock and prints the trace and position.    *)
(*                                                                         *)
(* A process that dies takes with it the events of what it had already     *)
(* written to the ledger; the exporter restores those from the ledger      *)
(* before the Crash. Two steps here are not Dispatch actions:              *)
(*  - Exit: a dispatch process returned. Every crew is back and nothing is *)
(*    left to decide, sail or settle but what waits on the sovereign.      *)
(*  - Crash with no crew at sea: Dispatch's Crash changes only atSea, so   *)
(*    dying with none at sea changes nothing.                              *)
(* A fully matched trace must end where the ledger did: every status,     *)
(* decision and count of runs, one petition per Task asked about, and one  *)
(* Voyage proposal per Task sent at L2 from outside a Voyage. Dispatch has *)
(* no petitions or proposals of its own; these check that a gate asks or   *)
(* proposes once, however often the process dies around it.               *)
(*                                                                         *)
(* The block below keeps a few recorded traces so spec/check.sh validates  *)
(* them on every run. spec/dispatch-trace-check.sh replaces it with every  *)
(* scenario of a fresh run. To refresh the block, run the exporter with    *)
(* THESEUS_TRACE_SET=sample.                                               *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

\* BEGIN TRACES
TraceNames == <<
  "a swarm of four under --max 2, one waiting for another; crash after RunStart:2 of process 0",
  "fallbacks: a retry after the provider fails mid-run, a chain that runs out, and the Task that waits for it held",
  "L0 asks before every dispatch: approved, declined, and asked once what it waits for is done; crash after ExecutionParked:1 of process 0",
  "L2 proposes a Voyage for a Task outside one and sails it; crash after ExecutionEnd:1 of process 0",
  "a Task waiting for two is held once both have finished, the quick one failed",
  "an independent Auditor with no other provider is held",
  "a Task stopped after the process died, whatever it was at, and the one waiting for it held; crash after TurnEnd:1 of process 0"
>>
Params == <<
  [parent |-> 1, children |-> {2, 3, 4, 5}, deps |-> {<<3, 4>>}, max |-> 2, chain |-> 1, autonomy |-> "L1", voyage |-> {2, 3, 4, 5}, crashes |-> 1],
  [parent |-> 1, children |-> {2, 3, 4}, deps |-> {<<3, 4>>}, max |-> 2, chain |-> 2, autonomy |-> "L1", voyage |-> {2, 3, 4}, crashes |-> 0],
  [parent |-> 1, children |-> {2, 3, 4}, deps |-> {<<2, 4>>}, max |-> 2, chain |-> 1, autonomy |-> "L0", voyage |-> {2, 3, 4}, crashes |-> 1],
  [parent |-> 1, children |-> {2, 3}, deps |-> {}, max |-> 2, chain |-> 1, autonomy |-> "L2", voyage |-> {2}, crashes |-> 1],
  [parent |-> 1, children |-> {2, 3, 4}, deps |-> {<<2, 4>>, <<3, 4>>}, max |-> 2, chain |-> 1, autonomy |-> "L1", voyage |-> {2, 3, 4}, crashes |-> 0],
  [parent |-> 1, children |-> {2, 3}, deps |-> {<<2, 3>>}, max |-> 2, chain |-> 1, autonomy |-> "L1", voyage |-> {2, 3}, crashes |-> 0],
  [parent |-> 1, children |-> {2, 3, 4}, deps |-> {<<2, 4>>}, max |-> 1, chain |-> 2, autonomy |-> "L1", voyage |-> {2, 3, 4}, crashes |-> 1]
>>
Durable == <<
  [status |-> {<<1, "done">>, <<2, "done">>, <<3, "done">>, <<4, "done">>, <<5, "done">>}, decision |-> {<<2, "dispatched">>, <<3, "dispatched">>, <<4, "dispatched">>, <<5, "dispatched">>}, runs |-> {<<2, 1>>, <<3, 1>>, <<4, 1>>, <<5, 1>>}, petitions |-> 0, proposals |-> 0],
  [status |-> {<<1, "blocked">>, <<2, "done">>, <<3, "failed">>, <<4, "blocked">>}, decision |-> {<<2, "dispatched">>, <<3, "dispatched">>, <<4, "held">>}, runs |-> {<<2, 2>>, <<3, 2>>, <<4, 0>>}, petitions |-> 0, proposals |-> 0],
  [status |-> {<<1, "blocked">>, <<2, "done">>, <<3, "blocked">>, <<4, "done">>}, decision |-> {<<2, "dispatched">>, <<3, "declined">>, <<4, "dispatched">>}, runs |-> {<<2, 1>>, <<3, 0>>, <<4, 1>>}, petitions |-> 3, proposals |-> 0],
  [status |-> {<<1, "done">>, <<2, "done">>, <<3, "done">>}, decision |-> {<<2, "dispatched">>, <<3, "dispatched">>}, runs |-> {<<2, 1>>, <<3, 1>>}, petitions |-> 0, proposals |-> 1],
  [status |-> {<<1, "blocked">>, <<2, "failed">>, <<3, "done">>, <<4, "blocked">>}, decision |-> {<<2, "dispatched">>, <<3, "dispatched">>, <<4, "held">>}, runs |-> {<<2, 1>>, <<3, 1>>, <<4, 0>>}, petitions |-> 0, proposals |-> 0],
  [status |-> {<<1, "blocked">>, <<2, "done">>, <<3, "blocked">>}, decision |-> {<<2, "dispatched">>, <<3, "held">>}, runs |-> {<<2, 1>>, <<3, 0>>}, petitions |-> 0, proposals |-> 0],
  [status |-> {<<1, "blocked">>, <<2, "failed">>, <<3, "done">>, <<4, "blocked">>}, decision |-> {<<2, "dispatched">>, <<3, "dispatched">>, <<4, "held">>}, runs |-> {<<2, 1>>, <<3, 1>>, <<4, 0>>}, petitions |-> 0, proposals |-> 0]
>>
Traces == <<
  <<
    [ev |-> "TaskDecided", task |-> 2, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 3, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "CrewStart", task |-> 3, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 2, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 3, s |-> "", n |-> 3, r |-> 0],
    [ev |-> "Crash", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "Word", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "CrewStart", task |-> 3, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunEnd", task |-> 2, s |-> "done", n |-> 2, r |-> 0],
    [ev |-> "CrewEnd", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "TaskSettled", task |-> 2, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 5, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 5, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 5, s |-> "", n |-> 4, r |-> 0],
    [ev |-> "RunEnd", task |-> 3, s |-> "done", n |-> 3, r |-> 0],
    [ev |-> "CrewEnd", task |-> 3, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "TaskSettled", task |-> 3, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 4, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 4, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 4, s |-> "", n |-> 5, r |-> 0],
    [ev |-> "RunEnd", task |-> 4, s |-> "done", n |-> 5, r |-> 0],
    [ev |-> "CrewEnd", task |-> 4, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "TaskSettled", task |-> 4, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "RunEnd", task |-> 5, s |-> "done", n |-> 4, r |-> 0],
    [ev |-> "CrewEnd", task |-> 5, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 5, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 1, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "Exit", task |-> 0, s |-> "", n |-> 0, r |-> 0]
  >>,
  <<
    [ev |-> "TaskDecided", task |-> 2, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 3, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "CrewStart", task |-> 3, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 2, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 3, s |-> "", n |-> 3, r |-> 0],
    [ev |-> "RunEnd", task |-> 3, s |-> "error", n |-> 3, r |-> 0],
    [ev |-> "RunEnd", task |-> 2, s |-> "error", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 3, s |-> "", n |-> 4, r |-> 3],
    [ev |-> "RunStart", task |-> 2, s |-> "", n |-> 5, r |-> 2],
    [ev |-> "RunEnd", task |-> 3, s |-> "error", n |-> 4, r |-> 0],
    [ev |-> "CrewEnd", task |-> 3, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "TaskSettled", task |-> 3, s |-> "failed", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 4, s |-> "held", n |-> 0, r |-> 0],
    [ev |-> "RunEnd", task |-> 2, s |-> "done", n |-> 5, r |-> 0],
    [ev |-> "CrewEnd", task |-> 2, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 2, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 1, s |-> "blocked", n |-> 0, r |-> 0],
    [ev |-> "Exit", task |-> 0, s |-> "", n |-> 0, r |-> 0]
  >>,
  <<
    [ev |-> "TaskDecided", task |-> 2, s |-> "asked", n |-> 0, r |-> 0],
    [ev |-> "Crash", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "Word", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 3, s |-> "asked", n |-> 0, r |-> 0],
    [ev |-> "Exit", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "Word", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 2, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 3, s |-> "declined", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "RunStart", task |-> 2, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunEnd", task |-> 2, s |-> "done", n |-> 2, r |-> 0],
    [ev |-> "CrewEnd", task |-> 2, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 2, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 4, s |-> "asked", n |-> 0, r |-> 0],
    [ev |-> "Exit", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "Word", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 4, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 4, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "RunStart", task |-> 4, s |-> "", n |-> 3, r |-> 0],
    [ev |-> "RunEnd", task |-> 4, s |-> "done", n |-> 3, r |-> 0],
    [ev |-> "CrewEnd", task |-> 4, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 4, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 1, s |-> "blocked", n |-> 0, r |-> 0],
    [ev |-> "Exit", task |-> 0, s |-> "", n |-> 0, r |-> 0]
  >>,
  <<
    [ev |-> "TaskDecided", task |-> 2, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 3, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "Crash", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "Word", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "CrewStart", task |-> 3, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 3, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 2, s |-> "", n |-> 3, r |-> 0],
    [ev |-> "RunEnd", task |-> 2, s |-> "done", n |-> 3, r |-> 0],
    [ev |-> "RunEnd", task |-> 3, s |-> "done", n |-> 2, r |-> 0],
    [ev |-> "CrewEnd", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "TaskSettled", task |-> 2, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "CrewEnd", task |-> 3, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 3, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 1, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "Exit", task |-> 0, s |-> "", n |-> 0, r |-> 0]
  >>,
  <<
    [ev |-> "TaskDecided", task |-> 2, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 3, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "CrewStart", task |-> 3, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 2, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunStart", task |-> 3, s |-> "", n |-> 3, r |-> 0],
    [ev |-> "RunEnd", task |-> 2, s |-> "failed", n |-> 2, r |-> 0],
    [ev |-> "CrewEnd", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "TaskSettled", task |-> 2, s |-> "failed", n |-> 0, r |-> 0],
    [ev |-> "RunEnd", task |-> 3, s |-> "done", n |-> 3, r |-> 0],
    [ev |-> "CrewEnd", task |-> 3, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 3, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 4, s |-> "held", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 1, s |-> "blocked", n |-> 0, r |-> 0],
    [ev |-> "Exit", task |-> 0, s |-> "", n |-> 0, r |-> 0]
  >>,
  <<
    [ev |-> "TaskDecided", task |-> 2, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "RunStart", task |-> 2, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "RunEnd", task |-> 2, s |-> "done", n |-> 2, r |-> 0],
    [ev |-> "CrewEnd", task |-> 2, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 2, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 3, s |-> "held", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 1, s |-> "blocked", n |-> 0, r |-> 0],
    [ev |-> "Exit", task |-> 0, s |-> "", n |-> 0, r |-> 0]
  >>,
  <<
    [ev |-> "TaskDecided", task |-> 2, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 2, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "RunStart", task |-> 2, s |-> "", n |-> 2, r |-> 0],
    [ev |-> "Crash", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "Stop", task |-> 2, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "RunEnd", task |-> 2, s |-> "stopped", n |-> 2, r |-> 0],
    [ev |-> "TaskSettled", task |-> 2, s |-> "failed", n |-> 0, r |-> 0],
    [ev |-> "Word", task |-> 0, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 3, s |-> "dispatched", n |-> 0, r |-> 0],
    [ev |-> "TaskDecided", task |-> 4, s |-> "held", n |-> 0, r |-> 0],
    [ev |-> "CrewStart", task |-> 3, s |-> "", n |-> 1, r |-> 0],
    [ev |-> "RunStart", task |-> 3, s |-> "", n |-> 3, r |-> 0],
    [ev |-> "RunEnd", task |-> 3, s |-> "done", n |-> 3, r |-> 0],
    [ev |-> "CrewEnd", task |-> 3, s |-> "", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 3, s |-> "done", n |-> 0, r |-> 0],
    [ev |-> "TaskSettled", task |-> 1, s |-> "blocked", n |-> 0, r |-> 0],
    [ev |-> "Exit", task |-> 0, s |-> "", n |-> 0, r |-> 0]
  >>
>>
\* END TRACES

VARIABLES status, decision, asked, sent, atSea, runs, open, ended, stopped, crashes, level, under,
          changes, word, order, heard, plans, named, again, picked, halts, said,
          t,     \* which trace
          l,     \* the position of its next event
          last   \* [Children -> the latest run of each Task, 0 before its first]

dvars == <<status, decision, asked, sent, atSea, runs, open, ended, stopped, crashes, level, under,
           changes, word, order, heard, plans, named, again, picked, halts, said>>

\* Dispatch with one trace's constants. `theseus dispatch` keeps the level it was
\* given. Whoever types it gives the word (Word, where a crash took the last one away). It picks no
\* parts and stops not everything at once: that is the bridge's.
D(p) == INSTANCE Dispatch WITH P <- p.parent, Children <- p.children, Deps <- p.deps,
          Max <- p.max, Chain <- p.chain, Autonomy <- p.autonomy, InVoyage <- p.voyage,
          MaxCrashes <- p.crashes, MaxChanges <- 0, MaxStops <- Cardinality(p.children),
          Orders <- FALSE, Plans <- {FALSE}, SameGoal <- {}, Cards <- FALSE, MaxHalts <- 0,
          MaxAgain <- 0

\* A dispatch process returns with every crew back, every Task decided that can be, every
\* dispatched one worked through and every status settled: what is left waits on the sovereign.
Returned(p) ==
    /\ sent = {}
    /\ \A x \in p.children :
         /\ decision[x] = "none" => \E a \in D(p)!DepsOf(x) : status[a] \notin D(p)!Finished
         /\ decision[x] = "dispatched" => ~D(p)!WorkLeft(x)
    /\ \A x \in D(p)!Tasks : D(p)!HasOwn(x) => status[x] = D(p)!Rollup(x)

Step(p, e) ==
  CASE e.ev = "TaskDecided" ->
         /\ IF decision[e.task] = "asked" THEN D(p)!Answer(e.task) ELSE D(p)!TaskDecided(e.task)
         /\ decision'[e.task] = e.s
         /\ UNCHANGED last
    [] e.ev = "CrewStart" ->
         D(p)!CrewStart(e.task) /\ e.n \in 1..p.max /\ UNCHANGED last
    [] e.ev = "RunStart" ->
         /\ D(p)!RunStart(e.task)
         /\ e.r = last[e.task]
         /\ last' = [last EXCEPT ![e.task] = e.n]
    [] e.ev = "Stop" ->
         D(p)!Stop(e.task) /\ UNCHANGED last
    [] e.ev = "RunEnd" ->
         D(p)!RunEnd(e.task) /\ ended'[e.task] = e.s /\ e.n = last[e.task] /\ UNCHANGED last
    [] e.ev = "CrewEnd" ->
         D(p)!CrewEnd(e.task) /\ e.n \in 0..(p.max - 1) /\ UNCHANGED last
    [] e.ev = "TaskSettled" ->
         D(p)!TaskSettled(e.task) /\ status'[e.task] = e.s /\ UNCHANGED last
    [] e.ev = "Word" ->
         /\ IF word THEN UNCHANGED dvars ELSE D(p)!Word
         /\ UNCHANGED last
    [] e.ev = "Crash" ->
         /\ IF sent = {} THEN UNCHANGED dvars ELSE D(p)!Crash
         /\ UNCHANGED last
    [] e.ev = "Exit" -> Returned(p) /\ UNCHANGED <<dvars, last>>
    [] OTHER -> FALSE

\* Params[k] is bound by a constant k, as INSTANCE needs its constants to be.
TraceInit ==
    /\ t \in DOMAIN Traces
    /\ l = 1
    /\ \E k \in DOMAIN Traces :
         k = t /\ D(Params[k])!Init /\ last = [x \in Params[k].children |-> 0]

TraceNext ==
  \/ /\ l \in DOMAIN Traces[t]
     /\ \E k \in DOMAIN Traces : k = t /\ Step(Params[k], Traces[k][l])
     /\ l' = l + 1
     /\ UNCHANGED t
  \/ /\ l = Len(Traces[t]) + 1     \* the whole trace matched
     /\ UNCHANGED <<dvars, t, l, last>>

SpecInvariants == \A k \in DOMAIN Traces : k = t => D(Params[k])!Invariants

\* The Tasks an L2 dispatch sent from outside a Voyage: one Voyage is proposed for each.
ProposedFor(p) ==
    {x \in p.children : p.autonomy = "L2" /\ x \notin p.voyage /\ decision[x] = "dispatched"}

\* A fully matched trace ends where the ledger did.
TraceEndsAsLedger ==
    l = Len(Traces[t]) + 1 =>
      /\ \A <<x, s>> \in Durable[t].status : status[x] = s
      /\ \A <<x, d>> \in Durable[t].decision : decision[x] = d
      /\ \A <<x, n>> \in Durable[t].runs : runs[x] = n
      /\ Durable[t].petitions = Cardinality(asked)
      /\ Durable[t].proposals = Cardinality(ProposedFor(Params[t]))
=============================================================================
