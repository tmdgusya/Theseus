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
(* the ledger. The sovereign may stop a dispatched Task while work is left *)
(* on it: that is written down first, and then its crew is aborted         *)
(* (AgentLoop's Abort). They may stop the parent while its children go on: *)
(* a child not sent yet is then declined.                                  *)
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
(*  - no attempt starts at a Task the sovereign stopped, no run ends as    *)
(*    stopped unless they did, and the Task settles as what became of it:  *)
(*    done only if its crew reported done before the abort reached it      *)
(*    (NoStartAfterStop, StoppedBySovereign, StoppedHonest; Articles 1, 5) *)
(* Liveness: every crew comes back and every status settles (Terminates).  *)
(*                                                                         *)
(* Action names match the crew events 1:1 (TaskDecided, TaskStopped,      *)
(* CrewStart, RunStart, CrewEnd, TaskSettled); RunEnd is the loop's AgentEnd, Answer  *)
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
          MaxCrashes, \* times the dispatcher process may die
          MaxStops    \* Tasks the sovereign may stop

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
          ended,     \* [Children -> how the latest run ended: "none" | "error" | "done" | "failed" | "stopped"]
          stopped,   \* Tasks the sovereign stopped, as the ledger holds it
          crashes,
          level,     \* the autonomy level in force
          under,     \* [Children -> the level t was decided under, "none" before]
          changes

vars == <<status, decision, asked, atSea, runs, open, ended, stopped, crashes, level, under, changes>>
levels == <<level, under, changes>>

DepsOf(t) == {a \in Children : <<a, t>> \in Deps}

\* The latest run failed at the provider, the chain has a model left, and nobody stopped the Task.
RetryLeft(t) == ended[t] = "error" /\ runs[t] < Chain /\ t \notin stopped

\* A dispatched Task with work left: no run yet, an open one, or a retry due. All that is left of
\* a stopped Task is to end its open run.
WorkLeft(t) == (runs[t] = 0 /\ t \notin stopped) \/ open[t] \/ RetryLeft(t)

\* The status a Task's own work earned, once it earned one.
HasOwn(t) == IF t = P THEN TRUE
             ELSE decision[t] \in {"held", "declined"}
                 \/ ((runs[t] > 0 \/ t \in stopped) /\ ~open[t] /\ ~RetryLeft(t))
Own(t) == IF t = P THEN "done"
          ELSE IF decision[t] \in {"held", "declined"} THEN "blocked"
          ELSE IF ended[t] = "done" THEN "done"
          ELSE IF t \in stopped /\ ended[t] # "failed" THEN "blocked"   \* like one they declined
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
    /\ stopped = {}
    /\ crashes = 0
    /\ level = Autonomy
    /\ under = [t \in Children |-> "none"]
    /\ changes = 0

\* The sovereign sets the autonomy level. What was decided stays; the next decision follows it.
SetLevel(v) ==
    /\ changes < MaxChanges /\ v # level
    /\ level' = v
    /\ changes' = changes + 1
    /\ UNCHANGED <<status, decision, asked, atSea, runs, open, ended, stopped, crashes, under>>

\* A child of a stopped parent is not sent, whatever it waits for: the sovereign's word stands.
DeclinedWithParent(t) ==
    /\ P \in stopped
    /\ decision[t] = "none"
    /\ decision' = [decision EXCEPT ![t] = "declined"]
    /\ status' = [status EXCEPT ![t] = "blocked"]
    /\ under' = [under EXCEPT ![t] = level]
    /\ UNCHANGED <<asked, atSea, runs, open, ended, stopped, crashes, level, changes>>

\* Decide a Task whose dependencies have all finished.
DecidedOnItsOwn(t) ==
    /\ P \notin stopped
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
    /\ UNCHANGED <<atSea, runs, open, ended, stopped, crashes, level, changes>>

TaskDecided(t) == DecidedOnItsOwn(t) \/ DeclinedWithParent(t)

\* The sovereign answers the gate's petition; the next dispatch reads the answer.
\* Stopping the parent answers it too: declined.
Answer(t) ==
    /\ decision[t] = "asked"
    /\ \/ /\ P \notin stopped
          /\ decision' = [decision EXCEPT ![t] = "dispatched"]
          /\ status' = [status EXCEPT ![t] = "active"]
       \/ /\ decision' = [decision EXCEPT ![t] = "declined"]
          /\ status' = [status EXCEPT ![t] = "blocked"]
    /\ UNCHANGED <<asked, atSea, runs, open, ended, stopped, crashes, levels>>

\* The sovereign stops a dispatched Task that has work left, at sea or not, or the parent while a
\* child is not finished (theseus_crew::stop then stops each child at sea as well). It is in the ledger
\* before the abort reaches the crew, so a process that dies in between leaves it stopped.
TaskStopped(t) ==
    /\ IF t = P THEN \E k \in Children : status[k] \notin Finished
                ELSE decision[t] = "dispatched" /\ WorkLeft(t)
    /\ t \notin stopped
    /\ Cardinality(stopped) < MaxStops
    /\ stopped' = stopped \cup {t}
    /\ UNCHANGED <<status, decision, asked, atSea, runs, open, ended, crashes, levels>>

\* A crew takes up a dispatched Task with work left, if a permit is free.
CrewStart(t) ==
    /\ decision[t] = "dispatched"
    /\ t \notin atSea
    /\ WorkLeft(t)
    /\ Cardinality(atSea) < Max
    /\ atSea' = atSea \cup {t}
    /\ UNCHANGED <<status, decision, asked, runs, open, ended, stopped, crashes, levels>>

\* An attempt: the first model of the chain, or the next one after a provider failure.
RunStart(t) ==
    /\ t \in atSea
    /\ ~open[t]
    /\ t \notin stopped
    /\ runs[t] = 0 \/ RetryLeft(t)
    /\ runs' = [runs EXCEPT ![t] = @ + 1]
    /\ open' = [open EXCEPT ![t] = TRUE]
    /\ ended' = [ended EXCEPT ![t] = "none"]
    /\ UNCHANGED <<status, decision, asked, atSea, stopped, crashes, levels>>

\* The run ends: a report, or a provider failure (error or refusal), or aborted because the
\* sovereign stopped the Task. A run may still end on its own before the abort reaches it.
RunEnd(t) ==
    /\ t \in atSea
    /\ open[t]
    /\ \E how \in {"error", "done", "failed"} \cup (IF t \in stopped THEN {"stopped"} ELSE {}) :
         ended' = [ended EXCEPT ![t] = how]
    /\ open' = [open EXCEPT ![t] = FALSE]
    /\ UNCHANGED <<status, decision, asked, atSea, runs, stopped, crashes, levels>>

\* The crew comes back once its last attempt ended and no retry is due, or before its first when
\* it was stopped.
CrewEnd(t) ==
    /\ t \in atSea
    /\ ~open[t]
    /\ runs[t] > 0 \/ t \in stopped
    /\ ~RetryLeft(t)
    /\ atSea' = atSea \ {t}
    /\ UNCHANGED <<status, decision, asked, runs, open, ended, stopped, crashes, levels>>

\* A Task's status follows its own work and its children's (on the dispatcher's thread only).
TaskSettled(t) ==
    /\ t \notin atSea
    /\ HasOwn(t)
    /\ status[t] # Rollup(t)
    /\ status' = [status EXCEPT ![t] = Rollup(t)]
    /\ UNCHANGED <<decision, asked, atSea, runs, open, ended, stopped, crashes, levels>>

\* The process dies: its crews die with it; the ledger (runs, decisions) stays.
Crash ==
    /\ crashes < MaxCrashes
    /\ atSea # {}
    /\ atSea' = {}
    /\ crashes' = crashes + 1
    /\ UNCHANGED <<status, decision, asked, runs, open, ended, stopped, levels>>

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
    \/ \E t \in Tasks : TaskStopped(t) \/ TaskSettled(t)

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
    /\ ended \in [Children -> {"none", "error", "done", "failed", "stopped"}]
    /\ stopped \subseteq Tasks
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

\* Charter Article 1: a run is stopped by the sovereign's word and nothing else.
StoppedBySovereign == \A t \in Children : ended[t] = "stopped" => t \in stopped

\* Charter Article 5: a stopped Task is not called done unless its crew reported so.
StoppedHonest ==
    \A t \in stopped \ {P} : status[t] \in Finished =>
        status[t] = (IF ended[t] \in {"done", "failed"} THEN ended[t] ELSE "blocked")

Invariants ==
    /\ TypeOK /\ AtMostMax /\ DepsFirst /\ SailOnlyDispatched /\ AskedFirst /\ HeldForGood
    /\ AttemptsBounded /\ SailingIsActive /\ ParentHonest
    /\ StoppedBySovereign /\ StoppedHonest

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

\* A stopped Task is not tried again: not on the next model, not by a later dispatch. It stays
\* stopped, and nothing more is sent for a stopped parent.
NoStartAfterStop ==
    [][/\ stopped \subseteq stopped'
       /\ \A t \in stopped \ {P} : runs'[t] = runs[t]
       /\ P \in stopped => \A t \in Children :
            decision'[t] = "dispatched" => decision[t] = "dispatched"]_vars

\* Every crew comes back, every Task is decided, and every status settles to a finished one,
\* the parent's included.
Terminates == <>[](Quiet /\ \A t \in Tasks : status[t] \in Finished)
=============================================================================
