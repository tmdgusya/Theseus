------------------------------ MODULE Logbook ------------------------------
(***************************************************************************)
(* Logbook: the ship's day in human words, with not one line embellished.  *)
(*                                                                         *)
(* The log is not a new source of truth. It is a view that shows the       *)
(* records (provenance) of the Ledger and Canon in human words. So         *)
(*   - every entry cites at least one provenance record that exists        *)
(*   - an entry that cites provenance from a dream is marked as a dream    *)
(*   - the Captain's (user's) signature goes only on entries that carry    *)
(*     the Captain's decision                                              *)
(*   - a wrong entry is never deleted or edited; a correction that points  *)
(*     to the original is appended                                         *)
(*   - every decision of the Captain eventually enters the log, under the  *)
(*     Captain's signature: an answer to a question (petition/N), or a     *)
(*     pick on a change to the World (proposal/N). What came of it is      *)
(*     work, and is signed by whoever did it                               *)
(* The engine stamps signatures and dream marks. The model (Herald)        *)
(* writes only the sentences.                                              *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxSrc, MaxLog

VARIABLES mode,   \* "awake" | "dreaming"
          src,    \* origin of the provenance: "waking" | "dream" | "captain"
          log     \* log entries: [cites, signer, dream, corrects, watch]

vars == <<mode, src, log>>

Ids(s) == 1..Len(s)
IsDream(c) == \E s \in c : src[s] = "dream"
Watch == IF mode = "dreaming" THEN "night" ELSE "day"
Entry(c, sg, k) == [cites |-> c, signer |-> sg, dream |-> IsDream(c), corrects |-> k, watch |-> Watch]

TypeOK ==
  /\ mode \in {"awake", "dreaming"}
  /\ \A s \in Ids(src) : src[s] \in {"waking", "dream", "captain"}
  /\ \A i \in Ids(log) : log[i].signer \in {"crew", "captain"} /\ log[i].watch \in {"day", "night"}
  /\ Len(log) <= MaxLog + MaxSrc   \* a decision is signed once

Init == mode = "awake" /\ src = <<>> /\ log = <<>>

(* A Captain's decision is written down and signed as part of deciding: nothing comes between. A   *)
(* mention by the crew does not stand for it                                                      *)
Signed == UNION {log[i].cites : i \in {j \in Ids(log) : log[j].signer = "captain"}}
Unsigned == {s \in Ids(src) : src[s] = "captain"} \ Signed

Sleep == Unsigned = {} /\ mode = "awake" /\ mode' = "dreaming" /\ UNCHANGED <<src, log>>
Wake  == mode = "dreaming" /\ mode' = "awake" /\ UNCHANGED <<src, log>>

(* A record appears. Awake: real work and the Captain's decisions; asleep: dreams *)
Event ==
  /\ Unsigned = {}
  /\ Len(src) < MaxSrc
  /\ \E o \in IF mode = "awake" THEN {"waking", "captain"} ELSE {"dream"} :
       src' = Append(src, o)
  /\ UNCHANGED <<mode, log>>

(* The crew writes an entry: it must cite provenance *)
Write ==
  /\ Unsigned = {}
  /\ Len(log) < MaxLog
  /\ \E c \in (SUBSET Ids(src)) \ {{}} : log' = Append(log, Entry(c, "crew", 0))
  /\ UNCHANGED <<mode, src>>

(* Correction: leave the original as is and append a new entry that points to it *)
Correct ==
  /\ Unsigned = {}
  /\ Len(log) < MaxLog
  /\ \E i \in Ids(log), c \in (SUBSET Ids(src)) \ {{}} :
       log' = Append(log, Entry(c, "crew", i))
  /\ UNCHANGED <<mode, src>>

(* Nothing else is written in the Captain's name (separate from the log limit) *)
LogCaptain ==
  /\ \E s \in Unsigned : log' = Append(log, Entry({s}, "captain", 0))
  /\ UNCHANGED <<mode, src>>

Terminated == Len(src) = MaxSrc /\ UNCHANGED vars

Next == Sleep \/ Wake \/ Event \/ Write \/ Correct \/ LogCaptain \/ Terminated

Spec == Init /\ [][Next]_vars /\ WF_vars(LogCaptain)

-----------------------------------------------------------------------------
\* No entry without provenance
EveryEntryCited == \A i \in Ids(log) : log[i].cites /= {} /\ log[i].cites \subseteq Ids(src)

\* An entry that cites a dream is marked as a dream. A dream never poses as reality
DreamMarked == \A i \in Ids(log) : log[i].dream = IsDream(log[i].cites)

\* The Captain's signature is never forged
CaptainNotForged ==
  \A i \in Ids(log) : log[i].signer = "captain" => \A s \in log[i].cites : src[s] = "captain"

\* A correction points to an earlier entry
CorrectionsPointBack == \A i \in Ids(log) : log[i].corrects < i

\* The log is never deleted or edited
LogAppendOnly == [][Len(log') >= Len(log) /\ \A i \in Ids(log) : log'[i] = log[i]]_vars

\* The Captain's decisions eventually enter the log, in the Captain's name
CaptainLogged ==
  \A s \in 1..MaxSrc : (s <= Len(src) /\ src[s] = "captain") ~> (s \in Signed)
=============================================================================
