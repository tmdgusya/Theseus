------------------------------- MODULE Goals -------------------------------
(***************************************************************************)
(* The life of a goal below the Vision: set, reached or dropped, and taken *)
(* up again. How the page gets into git is Canon.tla's; here a change is   *)
(* one step. This module specifies:                                        *)
(*  - only the sovereign's pick changes where a goal stands (Charter       *)
(*    Article 1), and a goal that ended stays on record (Article 3)        *)
(*  - no new work is offered for a goal that ended, and none goes out for  *)
(*    it by itself; the sovereign may still start what was offered         *)
(*    before (Articles 1 and 2)                                            *)
(*  - ending a goal stops no work: a stop is a decision of its own         *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS Goals,
          Short,     \* the goals for the next days or weeks: Voyages
          Tasks,
          MaxPicks   \* bound on exploration

ASSUME Short \subseteq Goals

VARIABLES goal,    \* goal[g]: "absent" | "active" | "done" | "abandoned"
          serves,  \* serves[t]: the goal it was offered for, "none" before
          task,    \* task[t]: "none" | "offered" | "under way" | "over"
          alone,   \* Tasks that went out without the sovereign's word for them
          picks    \* append-only: what the sovereign picked about goals

vars == <<goal, serves, task, alone, picks>>

Pick(kind, g) == [kind |-> kind, goal |-> g]

Init ==
    /\ goal = [g \in Goals |-> "absent"]
    /\ serves = [t \in Tasks |-> "none"]
    /\ task = [t \in Tasks |-> "none"]
    /\ alone = {}
    /\ picks = <<>>

Decide(kind, g, from, to) ==
    /\ Len(picks) < MaxPicks
    /\ goal[g] \in from
    /\ goal' = [goal EXCEPT ![g] = to]
    /\ picks' = Append(picks, Pick(kind, g))
    /\ UNCHANGED <<serves, task, alone>>

Set(g)    == Decide("set", g, {"absent"}, "active")
Reach(g)  == Decide("done", g, {"active"}, "done")
Drop(g)   == Decide("drop", g, {"active"}, "abandoned")
Reopen(g) == Decide("reopen", g, {"done", "abandoned"}, "active")

\* Theseus or a crew offers work for a goal that is under way
Offer(t, g) ==
    /\ task[t] = "none" /\ goal[g] = "active"
    /\ task' = [task EXCEPT ![t] = "offered"]
    /\ serves' = [serves EXCEPT ![t] = g]
    /\ UNCHANGED <<goal, alone, picks>>

\* The sovereign starts it, whatever became of the goal
Start(t) ==
    /\ task[t] = "offered"
    /\ task' = [task EXCEPT ![t] = "under way"]
    /\ UNCHANGED <<goal, serves, alone, picks>>

\* The dispatcher sends it inside a Voyage that is still under way
SendAlone(t) ==
    /\ task[t] = "offered"
    /\ serves[t] \in Short /\ goal[serves[t]] = "active"
    /\ task' = [task EXCEPT ![t] = "under way"]
    /\ alone' = alone \cup {t}
    /\ UNCHANGED <<goal, serves, picks>>

Finish(t) ==
    /\ task[t] = "under way"
    /\ task' = [task EXCEPT ![t] = "over"]
    /\ UNCHANGED <<goal, serves, alone, picks>>

Next ==
    \/ \E g \in Goals : Set(g) \/ Reach(g) \/ Drop(g) \/ Reopen(g)
    \/ \E t \in Tasks : Start(t) \/ SendAlone(t) \/ Finish(t) \/ \E g \in Goals : Offer(t, g)

Spec == Init /\ [][Next]_vars

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ goal \in [Goals -> {"absent", "active", "done", "abandoned"}]
    /\ task \in [Tasks -> {"none", "offered", "under way", "over"}]
    /\ serves \in [Tasks -> Goals \cup {"none"}]
    /\ alone \subseteq Tasks

\* Every step of a goal is a pick of the sovereign's about that goal, and one pick moves one goal
OnlyPicksMoveGoals ==
    [][\A g \in Goals : goal'[g] # goal[g] =>
         /\ Len(picks') = Len(picks) + 1 /\ picks'[Len(picks')].goal = g
         /\ \A h \in Goals \ {g} : goal'[h] = goal[h]]_vars

\* A goal that was set is never as if it had not been
NoGoalIsErased == [][\A g \in Goals : goal[g] # "absent" => goal'[g] # "absent"]_vars

NoNewWorkForAnEndedGoal ==
    [][\A t \in Tasks : (task[t] = "none" /\ task'[t] # "none") => goal[serves'[t]] = "active"]_vars

NothingGoesOutForAnEndedGoal ==
    [][\A t \in alone' \ alone : goal[serves[t]] = "active" /\ serves[t] \in Short]_vars

EndingStopsNothing == [][goal' # goal => UNCHANGED <<task, serves, alone>>]_vars

=============================================================================
