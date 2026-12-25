----------------------------- MODULE WordsAgain -----------------------------
(***************************************************************************)
(* Words.tla with a part that ended and is tried again: the new try hears  *)
(* what was said to the part before it and to the work both are part of.   *)
(* The same spec and the same properties, bounded another way: every Task  *)
(* has one run, no crew asks the sovereign anything, and there is a talk   *)
(* from the start; Words.cfg covers the rest.                              *)
(***************************************************************************)
EXTENDS Words

OneRunEach == talk /\ asked = {} /\ \A q, r \in R : q # r => runs[q].task # runs[r].task
=============================================================================
