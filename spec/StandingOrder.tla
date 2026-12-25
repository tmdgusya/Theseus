--------------------------- MODULE StandingOrder ---------------------------
(***************************************************************************)
(* Conversation.tla with the autonomy mode changing: the sovereign gives   *)
(* and ends the standing order "yolo" while offers are made, put off,      *)
(* started and worked, and while the process dies. The same spec and the   *)
(* same invariants, bounded the other way: fewer messages, more changes.   *)
(* Conversation.cfg keeps the mode still and looks at replies instead.     *)
(***************************************************************************)
EXTENDS Conversation
=============================================================================
