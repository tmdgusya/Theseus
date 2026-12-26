--------------------------- MODULE MemoryProgress ---------------------------
(***************************************************************************)
(* Memory.tla over time. Crashes and lost indexes come to an end in this   *)
(* world (MaxCrashes, MaxBreaks). Then the index has all of the source     *)
(* some day, and whoever searches is answered, also when nobody ever       *)
(* repairs the index.                                                      *)
(***************************************************************************)
EXTENDS Memory

\* Some process goes on indexing, and one that has the lock finishes
IndexingGoesOn ==
    /\ WF_vars(\E p \in Procs : IndexBegin(p))
    /\ \A p \in Procs : WF_vars(\E D \in SUBSET (1..work[p].upto) : IndexCommit(p, D))

\* An answer goes on
AnsweringGoesOn ==
    \A p \in Procs : WF_vars(\/ \E H \in SUBSET Hits(find[p].word) : Look(p, H)
                              \/ LookFails(p) \/ Resolve(p))

\* The index has all of the source some day, and from then on
CatchesUp == IndexingGoesOn => <>[]CaughtUp

\* Nothing is assumed of the index here: it may stay broken or behind for ever
AnswerComes == AnsweringGoesOn =>
    \A p \in Procs : (find[p].pc \in {"asked", "looked"}) ~> (find[p].pc = "answered")
=============================================================================
