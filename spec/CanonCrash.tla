----------------------------- MODULE CanonCrash -----------------------------
(***************************************************************************)
(* Canon.tla with inscribing taken step by step, and crashes between a     *)
(* decision, the commit and its record. A module of its own only for its   *)
(* bounds (CanonCrash.cfg): the steps, crashes and three Proposals at once *)
(* are too many states for a check that runs on every push.                *)
(***************************************************************************)
EXTENDS Canon
=============================================================================
