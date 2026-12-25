----------------------------- MODULE Dispatch -----------------------------
(***************************************************************************)
(* The crew dispatcher (theseus-crew): proposed Tasks become crew runs.     *)
(*                                                                         *)
(* A parent Task P has proposed Children, some waiting for others (Deps).  *)
(* The dispatcher decides each child once its dependencies are finished:   *)
(* it dispatches it, holds it (a dependency ended undone, or an            *)
(* independent Auditor has no provider to sail on), or asks the sovereign  *)
(* first (autonomy L0, or L1 outside a Voyage). Dispatched Tasks sail as   *)
(* crews, at most Max at once. A crew makes attempts: a run on the first   *)
(* model of the role's chain and, when the provider fails, a retry on the  *)
(* next. Statuses roll up from a Task's own report and its children's.     *)
(* The process may die with crews at sea; the next dispatch picks up from  *)
(* the ledger.                                                             *)
(*                                                                         *)
(* Safety:                                                                 *)
(*  - never more than Max crews at sea (AtMostMax)                         *)
(*  - a Task's run starts only after the Tasks it waits for are done       *)
(*    (DepsFirst)                                                          *)
(*  - only dispatched Tasks sail; a decision is made once (SailOnly-       *)
(*    Dispatched, DecidedOnce)                                             *)
(*  - outside its autonomy, a Task sails only if the sovereign approved    *)
(*    it (AskedFirst; Charter Article 1). The sovereign may change the     *)
(*    level while crews are at sea; it holds from the next decision on     *)
(*  - a Task is held only for a cause that cannot change (HeldForGood)     *)
(*  - a retry follows only a provider failure, within the chain, and       *)
(*    nothing settles a Task while one is due (RetryOnlyOnError,           *)
(*    AttemptsBounded, SailingIsActive)                                    *)
(*  - a parent is done only when all its children are (ParentHonest;       *)
(*    Charter Article 5)                                                   *)
(* Liveness: every crew comes back and every status settles (Terminates).  *)
(*                                                                         *)
(* Action names match the crew events 1:1 (TaskDecided, CrewStart,        *)
(* RunStart, CrewEnd, TaskSettled); RunEnd is the loop's AgentEnd, Answer  *)
(* is `theseus answer`, Crash is the process dying.                        *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS P,          \* the parent Task, whose own run already reported done
          Children,   \* the Tasks it proposed
          Deps,       \* <<a, b>>: b waits for a
          Max,        \* crews at sea at once (--max)
          Chain,      \* models in each role's chain: first attempt + fallbacks
          Autonomy,   \* the level it starts under: "L0" | "L1" | "L2"
          MaxChanges, \* times the sovereign may change the level
          InVoyage,   \* the children that serve inside a Voyage
          MaxCrashes  \* times the dispatcher process may die

\* The model's dependencies (a cfg file cannot write tuples): 3 waits for 2.
MCDeps == {<<2, 3>>}

Tasks == {P} \cup Children
Finished == {"done", "failed", "blocked", "partial"}

VARIABLES status,    \* [Tasks -> "proposed" | "active" | Finished]
          decision,  \* [Children -> "none" | "asked" | "dispatched" | "held" | "declined"]
          asked,     \* children whose dispatch waited for the sovereign
          atSea,     \* children with a crew at sea
          runs,      \* [Children -> attempts started]
          open,      \* [Children -> the latest run has not ended]
          ended,     \* [Children -> how the latest run ended: "none" | "error" | "done" | "failed"]
          crashes,
          level,     \* the autonomy level in force
          under,     \* [Children -> the level t was decided under, "none" before]
          changes

vars == <<status, decision, asked, atSea, runs, open, ended, crashes, level, under, changes>>
levels == <<level, under, changes>>

DepsOf(t) == {a \in Children : <<a, t>> \in Deps}

\* The latest run failed at the provider and the chain has a model left.
RetryLeft(t) == ended[t] = "error" /\ runs[t] < Chain

\* A dispatched Task with work left: no run yet, an open one, or a retry due.
WorkLeft(t) == runs[t] = 0 \/ open[t] \/ RetryLeft(t)

\* The status a Task's own work earned, once it earned one.
HasOwn(t) == IF t = P THEN TRUE
             ELSE decision[t] \in {"held", "declined"} \/ (runs[t] > 0 /\ ~open[t] /\ ~RetryLeft(t))
Own(t) == IF t = P THEN "done"
          ELSE IF decision[t] \in {"held", "declined"} THEN "blocked"
          ELSE IF ended[t] = "done" THEN "done"
          ELSE "failed"   \* a failed report, or every model of the chain failed

Kids(t) == IF t = P THEN Children ELSE {}

\* theseus_crew::rollup
Rollup(t) ==
    LET own == Own(t)
        ks == {status[k] : k \in Kids(t)} IN
    IF \E s \in ks : s \in {"proposed", "active"} THEN "active"
    ELSE IF own = "done" /\ ks \subseteq {"done"} THEN "done"
    ELSE IF own = "blocked" \/ "blocked" \in ks THEN "blocked"
    ELSE IF own = "failed" /\ ks \subseteq {"failed"} THEN "failed"
    ELSE "partial"

\* The autonomy level lets the dispatcher send t without asking.
Free(t) == level = "L2" \/ (level = "L1" /\ t \in InVoyage)

---------------------------------------------------------------------------
Init ==
    /\ status = [t \in Tasks |-> IF t = P THEN "active" ELSE "proposed"]
    /\ decision = [t \in Children |-> "none"]
    /\ asked = {}
    /\ atSea = {}
    /\ runs = [t \in Children |-> 0]
    /\ open = [t \in Children |-> FALSE]
    /\ ended = [t \in Children |-> "none"]
    /\ crashes = 0
    /\ level = Autonomy
    /\ under = [t \in Children |-> "none"]
    /\ changes = 0

\* The sovereign sets the autonomy level. What was decided stays; the next decision follows it.
SetLevel(v) ==
    /\ changes < MaxChanges /\ v # level
    /\ level' = v
    /\ changes' = changes + 1
    /\ UNCHANGED <<status, decision, asked, atSea, runs, open, ended, crashes, under>>

\* Decide a Task whose dependencies have all finished.
TaskDecided(t) ==
    /\ decision[t] = "none"
    /\ \A a \in DepsOf(t) : status[a] \in Finished
    /\ \/ /\ \E a \in DepsOf(t) : status[a] # "done"           \* it can never be done
          /\ decision' = [decision EXCEPT ![t] = "held"]
          /\ status' = [status EXCEPT ![t] = "blocked"]
          /\ UNCHANGED asked
       \/ /\ \A a \in DepsOf(t) : status[a] = "done"
          /\ \/ /\ Free(t)
                /\ decision' = [decision EXCEPT ![t] = "dispatched"]
                /\ status' = [status EXCEPT ![t] = "active"]
                /\ UNCHANGED asked
             \/ /\ ~Free(t)
                /\ decision' = [decision EXCEPT ![t] = "asked"]
                /\ asked' = asked \cup {t}
                /\ UNCHANGED status
             \/ /\ decision' = [decision EXCEPT ![t] = "held"]    \* no independent provider
                /\ status' = [status EXCEPT ![t] = "blocked"]
                /\ UNCHANGED asked
    /\ under' = [under EXCEPT ![t] = level]
    /\ UNCHANGED <<atSea, runs, open, ended, crashes, level, changes>>

\* The sovereign answers the gate's petition; the next dispatch reads the answer.
Answer(t) ==
    /\ decision[t] = "asked"
    /\ \/ /\ decision' = [decision EXCEPT ![t] = "dispatched"]
          /\ status' = [status EXCEPT ![t] = "active"]
       \/ /\ decision' = [decision EXCEPT ![t] = "declined"]
          /\ status' = [status EXCEPT ![t] = "blocked"]
    /\ UNCHANGED <<asked, atSea, runs, open, ended, crashes, levels>>

\* A crew takes up a dispatched Task with work left, if a permit is free.
CrewStart(t) ==
    /\ decision[t] = "dispatched"
    /\ t \notin atSea
    /\ WorkLeft(t)
    /\ Cardinality(atSea) < Max
    /\ atSea' = atSea \cup {t}
    /\ UNCHANGED <<status, decision, asked, runs, open, ended, crashes, levels>>

\* An attempt: the first model of the chain, or the next one after a provider failure.
RunStart(t) ==
    /\ t \in atSea
    /\ ~open[t]
    /\ runs[t] = 0 \/ RetryLeft(t)
    /\ runs' = [runs EXCEPT ![t] = @ + 1]
    /\ open' = [open EXCEPT ![t] = TRUE]
    /\ ended' = [ended EXCEPT ![t] = "none"]
    /\ UNCHANGED <<status, decision, asked, atSea, crashes, levels>>

\* The run ends: a report, or a provider failure (error or refusal).
RunEnd(t) ==
    /\ t \in atSea
    /\ open[t]
    /\ \E how \in {"error", "done", "failed"} : ended' = [ended EXCEPT ![t] = how]
    /\ open' = [open EXCEPT ![t] = FALSE]
    /\ UNCHANGED <<status, decision, asked, atSea, runs, crashes, levels>>

\* The crew comes back once its last attempt ended and no retry is due.
CrewEnd(t) ==
    /\ t \in atSea
    /\ ~open[t]
    /\ runs[t] > 0
    /\ ~RetryLeft(t)
    /\ atSea' = atSea \ {t}
    /\ UNCHANGED <<status, decision, asked, runs, open, ended, crashes, levels>>

\* A Task's status follows its own work and its children's (on the dispatcher's thread only).
TaskSettled(t) ==
    /\ t \notin atSea
    /\ HasOwn(t)
    /\ status[t] # Rollup(t)
    /\ status' = [status EXCEPT ![t] = Rollup(t)]
    /\ UNCHANGED <<decision, asked, atSea, runs, open, ended, crashes, levels>>

\* The process dies: its crews die with it; the ledger (runs, decisions) stays.
Crash ==
    /\ crashes < MaxCrashes
    /\ atSea # {}
    /\ atSea' = {}
    /\ crashes' = crashes + 1
    /\ UNCHANGED <<status, decision, asked, runs, open, ended, levels>>

\* Nothing left to do: every crew is back, every child decided and answered, every
\* dispatched one worked through, every status settled.
Quiet ==
    /\ atSea = {}
    /\ \A t \in Children : decision[t] \in {"dispatched", "held", "declined"}
    /\ \A t \in Children : decision[t] = "dispatched" => ~WorkLeft(t)
    /\ \A t \in Tasks : HasOwn(t) => status[t] = Rollup(t)

Done == Quiet /\ UNCHANGED vars

Next ==
    \/ Done
    \/ Crash
    \/ \E v \in {"L0", "L1", "L2"} : SetLevel(v)
    \/ \E t \in Children :
        TaskDecided(t) \/ Answer(t) \/ CrewStart(t) \/ RunStart(t) \/ RunEnd(t) \/ CrewEnd(t)
    \/ \E t \in Tasks : TaskSettled(t)

Fairness ==
    /\ \A t \in Children :
        /\ WF_vars(TaskDecided(t)) /\ WF_vars(Answer(t)) /\ WF_vars(CrewStart(t))
        /\ WF_vars(RunStart(t)) /\ WF_vars(RunEnd(t)) /\ WF_vars(CrewEnd(t))
    /\ \A t \in Tasks : WF_vars(TaskSettled(t))

Spec == Init /\ [][Next]_vars /\ Fairness

---------------------------------------------------------------------------
TypeOK ==
    /\ status \in [Tasks -> {"proposed", "active"} \cup Finished]
    /\ decision \in [Children -> {"none", "asked", "dispatched", "held", "declined"}]
    /\ asked \subseteq Children
    /\ atSea \subseteq Children
    /\ runs \in [Children -> 0..Chain]
    /\ open \in [Children -> BOOLEAN]
    /\ ended \in [Children -> {"none", "error", "done", "failed"}]
    /\ level \in {"L0", "L1", "L2"}
    /\ under \in [Children -> {"none", "L0", "L1", "L2"}]

AtMostMax == Cardinality(atSea) <= Max

DepsFirst == \A <<a, b>> \in Deps : runs[b] > 0 => status[a] = "done"

SailOnlyDispatched ==
    \A t \in Children : (t \in atSea \/ runs[t] > 0) => decision[t] = "dispatched"

\* Charter Article 1: what the autonomy level in force when a Task was decided does not cover, the
\* sovereign approves. (Stated
\* from the levels' definitions, not from Free, so that a wrong Free is caught.)
AskedFirst ==
    \A t \in Children :
        /\ decision[t] # "none" => under[t] # "none"
        /\ under[t] = "L0" /\ decision[t] = "dispatched" => t \in asked
        /\ under[t] = "L1" /\ decision[t] = "dispatched" /\ t \notin InVoyage => t \in asked

\* Charter Article 5: a Task is held only for a cause that cannot change any more.
HeldForGood == \A t \in Children : decision[t] = "held" => \A a \in DepsOf(t) : status[a] \in Finished

AttemptsBounded == \A t \in Children : runs[t] <= Chain

\* A crew works only a Task still in progress: nothing settles it while a retry is due.
SailingIsActive == \A t \in atSea : status[t] = "active"

\* Charter Article 5: a parent does not claim done for work that is not.
ParentHonest == status[P] = "done" => \A k \in Children : status[k] = "done"

Invariants ==
    /\ TypeOK /\ AtMostMax /\ DepsFirst /\ SailOnlyDispatched /\ AskedFirst /\ HeldForGood
    /\ AttemptsBounded /\ SailingIsActive /\ ParentHonest

DecidedOnce ==
    [][\A t \in Children :
        decision[t] \in {"dispatched", "held", "declined"} => decision'[t] = decision[t]]_vars

\* A decision keeps the level it was made under, and only the sovereign's step changes the level.
LevelStands ==
    [][ /\ \A t \in Children : under[t] # "none" => under'[t] = under[t]
        /\ \A t \in Children : under'[t] # under[t] => under'[t] = level
        /\ level' # level => \E v \in {"L0", "L1", "L2"} : SetLevel(v) ]_vars

RetryOnlyOnError ==
    [][\A t \in Children : runs'[t] > runs[t] /\ runs[t] > 0 => ended[t] = "error"]_vars

\* Every crew comes back, every Task is decided, and every status settles to a finished one,
\* the parent's included.
Terminates == <>[](Quiet /\ \A t \in Tasks : status[t] \in Finished)
=============================================================================
