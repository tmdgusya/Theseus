----------------------------- MODULE CanonCrash -----------------------------
(***************************************************************************)
(* Canon.tla with crashes between a decision, the commit and its record.   *)
(* A module of its own only for its bounds (CanonCrash.cfg): crashes and   *)
(* three Proposals at once are too many states for CI.                     *)
(***************************************************************************)
EXTENDS Canon
=============================================================================
