---------------------------- MODULE WordsAnswered ----------------------------
(***************************************************************************)
(* Words.tla over time: whoever says something to work under way gets an   *)
(* answer in the end, from its crew or from Theseus. It holds as long as   *)
(* crews go on, no step asks one question after the other for ever, and    *)
(* the sovereign answers what they are asked and talks with Theseus some   *)
(* day. One Task, as parts and new tries change nothing about it.          *)
(***************************************************************************)
EXTENDS Words

Fairness ==
    /\ WF_vars(Open)
    /\ \A t \in Tasks : WF_vars(Write(t)) /\ WF_vars(Begin(t)) /\ WF_vars(Settle(t))
    /\ \A r \in 1..MaxRuns : WF_vars(r \in R /\ Pick(r)) /\ SF_vars(r \in R /\ Works(r))

FairSpec == Spec /\ Fairness

EveryWordAnswered ==
    \A w \in 1..MaxWords : (Len(words) >= w) ~> (w <= Len(words) /\ (Answered(w) \/ w \in passed))

=============================================================================
