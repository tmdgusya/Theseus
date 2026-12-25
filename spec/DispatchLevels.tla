--------------------------- MODULE DispatchLevels ---------------------------
(***************************************************************************)
(* Dispatch.tla with the sovereign changing the autonomy level while the   *)
(* dispatcher decides and crews are at sea. The same spec and the same     *)
(* properties, bounded the other way: fewer Tasks, more changes.           *)
(* Dispatch.cfg keeps the level still and looks at the swarm instead.      *)
(***************************************************************************)
EXTENDS Dispatch
=============================================================================
