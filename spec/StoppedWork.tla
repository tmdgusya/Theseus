---------------------------- MODULE StoppedWork ----------------------------
(***************************************************************************)
(* Conversation.tla after the sovereign stopped work, while a standing     *)
(* order starts what Theseus offers. One Task is ordered and stopped; the  *)
(* others are offered in its place, with its title, in answer to a message *)
(* about it (which may be a word that its crew did not hear any more), or  *)
(* in the place of such an offer. The same spec and the same invariants;   *)
(* nobody crashes here.                                                    *)
(***************************************************************************)
EXTENDS Conversation
=============================================================================
