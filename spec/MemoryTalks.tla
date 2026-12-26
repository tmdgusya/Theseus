---------------------------- MODULE MemoryTalks ----------------------------
(***************************************************************************)
(* Memory.tla with two conversations and one process: what is found of     *)
(* another conversation, and what this one no longer sends. Memory.cfg has *)
(* two processes that share the index, and one conversation.               *)
(***************************************************************************)
EXTENDS Memory
=============================================================================
