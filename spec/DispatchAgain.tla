---------------------------- MODULE DispatchAgain ----------------------------
(***************************************************************************)
(* Dispatch.tla with parts that wait for one that ended undone: it was     *)
(* stopped, alone or with everything, or it failed, or it was held for     *)
(* another. The sovereign picks what waits, and what it waits for starts   *)
(* again with it. The same spec and the same properties, bounded another   *)
(* way.                                                                    *)
(***************************************************************************)
EXTENDS Dispatch
=============================================================================
