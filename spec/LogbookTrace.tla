---------------------------- MODULE LogbookTrace ----------------------------
(***************************************************************************)
(* Trace validation for Logbook: every logbook the real `theseus` binary   *)
(* writes must be a behavior of the spec.                                  *)
(*                                                                         *)
(* Traces holds one observed history per scenario, written by              *)
(* crates/theseus/tests/logbook_trace.rs from the ledger the binary left   *)
(* behind, in commit order. The exporter maps the ledger onto the spec:    *)
(*   Source  a record an entry cites, numbered in the order it appeared:   *)
(*           exec/N and exec/N#S carry their execution's origin (gate      *)
(*           counts as waking); petition/N is the asking execution's       *)
(*           question until the sovereign answers, and from then on the    *)
(*           Captain's decision ("captain"). proposal/N is the same: its   *)
(*           author's until the sovereign decides it. A cite of log/N      *)
(*           stands for what entry N cites. Every decision is a Source,    *)
(*           cited or not, so TraceEndsLogged sees them all.               *)
(*   Entry   a logbook row: its cites as Source numbers, signer "captain"  *)
(*           or "crew" (any role), and its dream mark, watch and corrected *)
(*           entry exactly as the ledger stored them.                      *)
(*   Sleep/Wake  the ship's mode follows whoever acts: a dream execution   *)
(*           or a dream record needs "dreaming", everything else "awake".  *)
(* Each Entry must be Write, Correct or LogCaptain producing exactly the    *)
(* stored row, so a dream mark, signature or watch the spec would not      *)
(* stamp leaves no successor: TLC reports a deadlock at that event.        *)
(*                                                                         *)
(* The block below keeps a few recorded traces so spec/check.sh validates  *)
(* them on every run. spec/logbook-trace-check.sh replaces it with every   *)
(* scenario of a fresh run of the binary. To refresh the block, run the    *)
(* exporter with THESEUS_TRACE_SET=sample.                                 *)
(***************************************************************************)
EXTENDS Logbook

\* BEGIN TRACES
TraceNames == <<
  "waking entries cite executions, calls and entries",
  "dream entries carry the dream mark and the night watch",
  "corrections are appended and point back",
  "the captain's decision is logged and signed captain"
>>
TraceMaxSrc == 4
TraceMaxLog == 6
Traces == <<
  <<
    [ev |-> "Source", origin |-> "waking", ref |-> "exec/1"],
    [ev |-> "Source", origin |-> "waking", ref |-> "exec/1#1"],
    [ev |-> "Entry", cites |-> {1}, signer |-> "crew", dream |-> FALSE, corrects |-> 0, watch |-> "day", ref |-> "log/1"],
    [ev |-> "Entry", cites |-> {2}, signer |-> "crew", dream |-> FALSE, corrects |-> 0, watch |-> "day", ref |-> "log/2"],
    [ev |-> "Source", origin |-> "waking", ref |-> "exec/2"],
    [ev |-> "Entry", cites |-> {1, 3}, signer |-> "crew", dream |-> FALSE, corrects |-> 0, watch |-> "day", ref |-> "log/3"]
  >>,
  <<
    [ev |-> "Source", origin |-> "waking", ref |-> "exec/1"],
    [ev |-> "Entry", cites |-> {1}, signer |-> "crew", dream |-> FALSE, corrects |-> 0, watch |-> "day", ref |-> "log/1"],
    [ev |-> "Sleep"],
    [ev |-> "Source", origin |-> "dream", ref |-> "exec/2"],
    [ev |-> "Source", origin |-> "dream", ref |-> "exec/2#1"],
    [ev |-> "Entry", cites |-> {2}, signer |-> "crew", dream |-> TRUE, corrects |-> 0, watch |-> "night", ref |-> "log/2"],
    [ev |-> "Entry", cites |-> {1}, signer |-> "crew", dream |-> FALSE, corrects |-> 0, watch |-> "night", ref |-> "log/3"],
    [ev |-> "Entry", cites |-> {1, 3}, signer |-> "crew", dream |-> TRUE, corrects |-> 0, watch |-> "night", ref |-> "log/4"],
    [ev |-> "Wake"],
    [ev |-> "Source", origin |-> "waking", ref |-> "exec/3"],
    [ev |-> "Entry", cites |-> {2}, signer |-> "crew", dream |-> TRUE, corrects |-> 0, watch |-> "day", ref |-> "log/5"],
    [ev |-> "Entry", cites |-> {2, 4}, signer |-> "crew", dream |-> TRUE, corrects |-> 0, watch |-> "day", ref |-> "log/6"]
  >>,
  <<
    [ev |-> "Source", origin |-> "waking", ref |-> "exec/1"],
    [ev |-> "Source", origin |-> "waking", ref |-> "exec/1#1"],
    [ev |-> "Entry", cites |-> {1}, signer |-> "crew", dream |-> FALSE, corrects |-> 0, watch |-> "day", ref |-> "log/1"],
    [ev |-> "Entry", cites |-> {2}, signer |-> "crew", dream |-> FALSE, corrects |-> 1, watch |-> "day", ref |-> "log/2"],
    [ev |-> "Sleep"],
    [ev |-> "Source", origin |-> "dream", ref |-> "exec/2"],
    [ev |-> "Entry", cites |-> {3}, signer |-> "crew", dream |-> TRUE, corrects |-> 1, watch |-> "night", ref |-> "log/3"],
    [ev |-> "Entry", cites |-> {3}, signer |-> "crew", dream |-> TRUE, corrects |-> 2, watch |-> "night", ref |-> "log/4"],
    [ev |-> "Wake"],
    [ev |-> "Source", origin |-> "waking", ref |-> "exec/3"],
    [ev |-> "Entry", cites |-> {4}, signer |-> "crew", dream |-> FALSE, corrects |-> 4, watch |-> "day", ref |-> "log/5"]
  >>,
  <<
    [ev |-> "Source", origin |-> "waking", ref |-> "exec/1"],
    [ev |-> "Entry", cites |-> {1}, signer |-> "crew", dream |-> FALSE, corrects |-> 0, watch |-> "day", ref |-> "log/1"],
    [ev |-> "Source", origin |-> "captain", ref |-> "petition/1 answered"],
    [ev |-> "Entry", cites |-> {2}, signer |-> "captain", dream |-> FALSE, corrects |-> 0, watch |-> "day", ref |-> "log/2"],
    [ev |-> "Entry", cites |-> {2}, signer |-> "crew", dream |-> FALSE, corrects |-> 0, watch |-> "day", ref |-> "log/3"]
  >>
>>
\* END TRACES

VARIABLES t, l   \* which trace, and the position of its next event

Stored(e) == [cites |-> e.cites, signer |-> e.signer, dream |-> e.dream,
              corrects |-> e.corrects, watch |-> e.watch]

(* One observed event as one spec step. The stored row is pinned first, so *)
(* the spec's own action has to produce it.                                *)
Match(e) ==
  CASE e.ev = "Sleep"  -> Sleep
    [] e.ev = "Wake"   -> Wake
    [] e.ev = "Source" -> (src' = Append(src, e.origin) /\ Event)
    [] e.ev = "Entry"  -> (log' = Append(log, Stored(e)) /\ (Write \/ Correct \/ LogCaptain))
    [] OTHER           -> FALSE

TraceInit == Init /\ t \in DOMAIN Traces /\ l = 1

TraceNext ==
  \/ /\ l \in DOMAIN Traces[t]
     /\ Match(Traces[t][l])
     /\ l' = l + 1
     /\ UNCHANGED t
  \/ /\ l = Len(Traces[t]) + 1     \* the whole trace matched
     /\ UNCHANGED <<vars, t, l>>

\* CaptainLogged on a finished trace: every decision the Captain made is signed.
TraceEndsLogged ==
  l = Len(Traces[t]) + 1 => \A s \in Ids(src) : src[s] = "captain" => s \in Signed
=============================================================================
