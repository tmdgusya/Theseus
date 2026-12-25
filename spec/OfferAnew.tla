----------------------------- MODULE OfferAnew -----------------------------
(***************************************************************************)
(* Conversation.tla while Theseus offers work anew: three Tasks, two of    *)
(* them with the same title, so that one offer takes the place of another, *)
(* named or not, of two at once, or of one that took a place itself, while *)
(* the sovereign picks, puts off or leaves it to a standing order. The     *)
(* same spec and the same invariants; nobody crashes or stops work here.   *)
(***************************************************************************)
EXTENDS Conversation
=============================================================================
