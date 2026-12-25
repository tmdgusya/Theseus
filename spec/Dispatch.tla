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
(* A Task is dispatched only when a crew can take it at once: the decision *)
(* takes one of the Max seats, so nobody is queued behind the crews out,   *)
(* and a new level or a crash finds the others undecided.                  *)
(* The process may die with crews at sea; the next dispatch picks up from  *)
(* the ledger, and needs no word for it: the work was started once. The    *)
(* sovereign may stop a dispatched Task while work is left on it, whether  *)
(* or not a crew is at it: that is written down first, and then its crew   *)
(* is aborted (AgentLoop's Abort). They may stop the parent while its      *)
(* children go on: a child not sent yet is then declined.                  *)
(* The sovereign asks for a dispatcher (a word), or their standing order   *)
(* sends one (yolo, which decides at L2 while it stands). Or they picked   *)
(* P's parts: with P itself, on a card that said that it starts what it    *)
(* plans, or later, on a card that named them (Parts.tla). Such a pick     *)
(* sends those parts and no others, and nobody asks about them again.      *)
(*                                                                         *)
(* Safety:                                                                 *)
(*  - never more than Max crews at sea, nor more Tasks sent out than that  *)
(*    (AtMostMax, SeatsBounded)                                            *)
(*  - a Task's run starts only after the Tasks it waits for are done       *)
(*    (DepsFirst)                                                          *)
(*  - only dispatched Tasks sail; a decision is made once (SailOnly-       *)
(*    Dispatched, DecidedOnce)                                             *)
(*  - outside its autonomy, a Task sails only if the sovereign approved    *)
(*    it, on its own or with the parts they picked (AskedFirst; Charter    *)
(*    Article 1). The sovereign may change the level while crews are at    *)
(*    sea; it holds from the next decision on                              *)
(*  - without a word only the standing order decides a Task, or a pick     *)
(*    that covers it (NothingUnasked; Article 1). What P's own start said  *)
(*    covers only parts that serve what P serves, and none once the        *)
(*    sovereign wants to be asked before any work starts (L0)              *)
(*  - a Task is held only for a cause that cannot change (HeldForGood)     *)
(*  - a retry follows only a provider failure, within the chain, and       *)
(*    nothing settles a Task while one is due (RetryOnlyOnError,           *)
(*    AttemptsBounded, SailingIsActive)                                    *)
(*  - a parent is done only when all its children are (ParentHonest;       *)
(*    Charter Article 5)                                                   *)
(*  - a Task the sovereign stopped starts no attempt and gets no crew any  *)
(*    more, also after a crash, and nothing more is sent for a stopped     *)
(*    parent; the others sail on (StoppedStaysAshore, NoStartAfterStop,    *)
(*    OneStopStopsOne; Article 1)                                          *)
(*  - no run ends as stopped unless they stopped it, and the Task settles  *)
(*    as done only if its crew reported done before the abort reached it   *)
(*    (StoppedBySovereign, StoppedHonest; Articles 1, 5)                   *)
(* Liveness: every crew comes back and every status settles (Terminates).  *)
(*                                                                         *)
(* Action names match the crew events 1:1 (TaskDecided, CrewStart,        *)
(* RunStart, Stop, CrewEnd, TaskSettled); RunEnd is the loop's AgentEnd,   *)
(* Answer is `theseus answer`, Stop is `theseus stop` or `/stop` on the    *)
(* bridge, Crash is the process dying.                                     *)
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
          Orders,     \* whether a standing order may send the dispatcher, without a word
          Plans,      \* what the card P was started from may have said: {TRUE} "and starts what
                      \* it plans", {FALSE} nothing of it, BOOLEAN either
          SameGoal,   \* the children that serve what P serves
          Cards,      \* whether a card may name children for the sovereign to start
          MaxCrashes, \* times the dispatcher process may die
          MaxStops    \* Tasks the sovereign may stop

\* The model's dependencies (a cfg file cannot write tuples): 3 waits for 2.
MCDeps == {<<2, 3>>}

Tasks == {P} \cup Children
Finished == {"done", "failed", "blocked", "partial"}

VARIABLES status,    \* [Tasks -> "proposed" | "active" | Finished]
          decision,  \* [Children -> "none" | "asked" | "dispatched" | "held" | "declined"]
          asked,     \* children whose dispatch waited for the sovereign
          sent,      \* children with a seat: a crew of this process is at sea or about to be
          atSea,     \* children with a crew at sea
          runs,      \* [Children -> attempts started]
          open,      \* [Children -> the latest run has not ended]
          ended,     \* [Children -> how the latest run ended: "none" | "error" | "done" | "failed" | "stopped"]
          stopped,   \* Tasks the sovereign stopped, as the ledger holds it
          crashes,
          level,     \* the autonomy level in force
          under,     \* [Children -> the level t was decided under, "none" before]
          changes,
          word,      \* the sovereign asked for this dispatcher; otherwise their standing order did
          plans,     \* the card P was started from said that it starts what it plans
          named      \* children the sovereign started from a card that named them

vars == <<status, decision, asked, sent, atSea, runs, open, ended, stopped, crashes, level, under,
          changes, word, plans, named>>
picks == <<plans, named>>
levels == <<level, under, changes, word, picks>>

DepsOf(t) == {a \in Children : <<a, t>> \in Deps}

\* The latest run failed at the provider and the chain has a model left.
RetryLeft(t) == ended[t] = "error" /\ runs[t] < Chain

\* A dispatched Task with work left: no run yet, an open one, or a retry due. All that is left of
\* a stopped Task is to end its open run.
WorkLeft(t) == open[t] \/ (t \notin stopped /\ (runs[t] = 0 \/ RetryLeft(t)))

\* The status a Task's own work earned, once it earned one.
HasOwn(t) == IF t = P THEN TRUE
             ELSE decision[t] \in {"held", "declined"}
                 \/ (decision[t] = "dispatched" /\ ~WorkLeft(t))
Own(t) == IF t = P THEN "done"
          ELSE IF decision[t] \in {"held", "declined"} THEN "blocked"
          ELSE IF ended[t] = "done" THEN "done"
          ELSE "failed"   \* a failed report, every model of the chain failed, or it was stopped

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

\* The sovereign picked t: by name, or with P, whose card said so. The latter gives way to a later
\* wish to be asked before any work starts.
Covered(t) == t \in named \/ (plans /\ t \in SameGoal /\ level # "L0")

\* The dispatcher may send t without asking: by the autonomy level, or because it was picked.
Free(t) == level = "L2" \/ (level = "L1" /\ t \in InVoyage) \/ Covered(t)

\* The dispatcher may decide t: the sovereign asked for it, their standing order is in force, or
\* they picked t.
MayDecide(t) == word \/ level = "L2" \/ Covered(t)

\* A crew can take one more Task at once.
SeatFree == Cardinality(sent) < Max

\* Who sends a new process's dispatcher.
Senders == IF Orders THEN BOOLEAN ELSE {TRUE}

---------------------------------------------------------------------------
Init ==
    /\ status = [t \in Tasks |-> IF t = P THEN "active" ELSE "proposed"]
    /\ decision = [t \in Children |-> "none"]
    /\ asked = {}
    /\ sent = {}
    /\ atSea = {}
    /\ runs = [t \in Children |-> 0]
    /\ open = [t \in Children |-> FALSE]
    /\ ended = [t \in Children |-> "none"]
    /\ stopped = {}
    /\ crashes = 0
    /\ level = Autonomy
    /\ under = [t \in Children |-> "none"]
    /\ changes = 0
    /\ word \in Senders
    /\ plans \in Plans
    /\ named = {}

\* The sovereign sets the autonomy level. What was decided stays; the next decision follows it.
SetLevel(v) ==
    /\ changes < MaxChanges /\ v # level
    /\ level' = v
    /\ changes' = changes + 1
    /\ UNCHANGED <<status, decision, asked, sent, atSea, runs, open, ended, stopped, crashes, under, word, picks>>

\* `/dispatch` or `/resume` after a standing order sent the dispatcher.
Word ==
    /\ ~word
    /\ word' = TRUE
    /\ UNCHANGED <<status, decision, asked, sent, atSea, runs, open, ended, stopped, crashes, level,
                   under, changes, picks>>

\* The sovereign starts the children a card names, with one pick. It shows those that nobody has
\* decided and that no pick covers; one that came after it was drawn is not among them.
StartParts(S) ==
    /\ Cards /\ P \notin stopped
    /\ S # {} /\ \A t \in S : decision[t] = "none" /\ ~Covered(t)
    /\ named' = named \cup S
    /\ UNCHANGED <<status, decision, asked, sent, atSea, runs, open, ended, stopped, crashes, level,
                   under, changes, word, plans>>

\* A child of a stopped parent is not sent, whatever it waits for: the sovereign's word stands.
DeclinedWithParent(t) ==
    /\ P \in stopped
    /\ decision[t] = "none"
    /\ decision' = [decision EXCEPT ![t] = "declined"]
    /\ status' = [status EXCEPT ![t] = "blocked"]
    /\ under' = [under EXCEPT ![t] = level]
    /\ UNCHANGED <<asked, sent, atSea, runs, open, ended, stopped, crashes, level, changes, word, picks>>

\* Decide a Task whose dependencies have all finished. Without a seat it is not sent yet, and stays
\* undecided.
DecidedOnItsOwn(t) ==
    /\ MayDecide(t)
    /\ P \notin stopped
    /\ decision[t] = "none"
    /\ \A a \in DepsOf(t) : status[a] \in Finished
    /\ \/ /\ \E a \in DepsOf(t) : status[a] # "done"           \* it can never be done
          /\ decision' = [decision EXCEPT ![t] = "held"]
          /\ status' = [status EXCEPT ![t] = "blocked"]
          /\ UNCHANGED <<asked, sent>>
       \/ /\ \A a \in DepsOf(t) : status[a] = "done"
          /\ \/ /\ Free(t)
                /\ decision' = [decision EXCEPT ![t] = "dispatched"]
                /\ SeatFree
                /\ sent' = sent \cup {t}
                /\ status' = [status EXCEPT ![t] = "active"]
                /\ UNCHANGED asked
             \/ /\ ~Free(t)
                /\ decision' = [decision EXCEPT ![t] = "asked"]
                /\ asked' = asked \cup {t}
                /\ UNCHANGED <<status, sent>>
             \/ /\ decision' = [decision EXCEPT ![t] = "held"]    \* no independent provider
                /\ status' = [status EXCEPT ![t] = "blocked"]
                /\ UNCHANGED <<asked, sent>>
    /\ under' = [under EXCEPT ![t] = level]
    /\ UNCHANGED <<atSea, runs, open, ended, stopped, crashes, level, changes, word, picks>>

TaskDecided(t) == DecidedOnItsOwn(t) \/ DeclinedWithParent(t)

\* The sovereign answers the gate's petition; the next dispatch reads the answer, once a crew can
\* go. Stopping the parent answers it too: declined.
Answer(t) ==
    /\ decision[t] = "asked"
    /\ \/ /\ P \notin stopped
          /\ SeatFree
          /\ sent' = sent \cup {t}
          /\ decision' = [decision EXCEPT ![t] = "dispatched"]
          /\ status' = [status EXCEPT ![t] = "active"]
       \/ /\ decision' = [decision EXCEPT ![t] = "declined"]
          /\ status' = [status EXCEPT ![t] = "blocked"]
          /\ UNCHANGED sent
    /\ UNCHANGED <<asked, atSea, runs, open, ended, stopped, crashes, levels>>

\* The sovereign stops a dispatched Task that has work left, whether or not a crew is at it, or the
\* parent while a child is not finished (theseus_crew::stop then stops each child with work left as
\* well). It is in the ledger before the abort reaches the crew, so a process that dies in between
\* leaves it stopped. A crew that was about to set out does not.
Stop(t) ==
    /\ IF t = P THEN \E k \in Children : status[k] \notin Finished
                ELSE decision[t] = "dispatched" /\ WorkLeft(t)
    /\ t \notin stopped
    /\ Cardinality(stopped) < MaxStops
    /\ stopped' = stopped \cup {t}
    /\ sent' = sent \ ({t} \ atSea)
    /\ UNCHANGED <<status, decision, asked, atSea, runs, open, ended, crashes, levels>>

\* A crew takes up the Task it was sent for; or, if there is a seat, a dispatched one with work left
\* that a dead process was cut off from.
CrewStart(t) ==
    /\ decision[t] = "dispatched"
    /\ t \notin atSea
    /\ t \notin stopped
    /\ WorkLeft(t)
    /\ t \in sent \/ SeatFree
    /\ sent' = sent \cup {t}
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
    /\ UNCHANGED <<status, decision, asked, sent, atSea, stopped, crashes, levels>>

\* The run ends: a report, or a provider failure (error or refusal), or aborted because the
\* sovereign stopped the Task. A run may still end on its own before the abort reaches it. A stopped
\* run no crew is at is ended too: nothing resumes it.
RunEnd(t) ==
    /\ open[t]
    /\ \/ /\ t \in atSea
          /\ \E how \in {"error", "done", "failed"} : ended' = [ended EXCEPT ![t] = how]
       \/ /\ t \in stopped
          /\ ended' = [ended EXCEPT ![t] = "stopped"]
    /\ open' = [open EXCEPT ![t] = FALSE]
    /\ UNCHANGED <<status, decision, asked, sent, atSea, runs, stopped, crashes, levels>>

\* The crew comes back once its last attempt ended and no retry is due, or before its first when
\* it was stopped.
CrewEnd(t) ==
    /\ t \in atSea
    /\ ~WorkLeft(t)
    /\ atSea' = atSea \ {t}
    /\ sent' = sent \ {t}
    /\ UNCHANGED <<status, decision, asked, runs, open, ended, stopped, crashes, levels>>

\* A Task's status follows its own work and its children's (on the dispatcher's thread only).
TaskSettled(t) ==
    /\ t \notin sent
    /\ HasOwn(t)
    /\ status[t] # Rollup(t)
    /\ status' = [status EXCEPT ![t] = Rollup(t)]
    /\ UNCHANGED <<decision, asked, sent, atSea, runs, open, ended, stopped, crashes, levels>>

\* The process dies: its crews die with it; the ledger (runs, decisions, stops) stays. The next one
\* goes on with what was cut off. It decides more only if the sovereign asks it to, if theirs was the
\* word this one was sent with, under their standing order, or what they picked.
Crash ==
    /\ crashes < MaxCrashes
    /\ sent # {}
    /\ sent' = {}
    /\ atSea' = {}
    /\ crashes' = crashes + 1
    /\ word' \in Senders
    /\ UNCHANGED <<status, decision, asked, runs, open, ended, stopped, level, under, changes, picks>>

\* Nothing left to do: every crew is back, every child decided and answered, every
\* dispatched one worked through, every status settled.
Quiet ==
    /\ sent = {}
    /\ \A t \in Children : decision[t] \in {"dispatched", "held", "declined"}
    /\ \A t \in Children : decision[t] = "dispatched" => ~WorkLeft(t)
    /\ \A t \in Tasks : HasOwn(t) => status[t] = Rollup(t)

Done == Quiet /\ UNCHANGED vars

Next ==
    \/ Done
    \/ Crash
    \/ Word
    \/ \E v \in {"L0", "L1", "L2"} : SetLevel(v)
    \/ \E S \in SUBSET Children : StartParts(S)
    \/ \E t \in Children :
        TaskDecided(t) \/ Answer(t) \/ CrewStart(t) \/ RunStart(t) \/ RunEnd(t) \/ CrewEnd(t)
    \/ \E t \in Tasks : Stop(t) \/ TaskSettled(t)

Fairness ==
    /\ WF_vars(Word)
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
    /\ sent \subseteq Children
    /\ atSea \subseteq Children
    /\ word \in BOOLEAN
    /\ plans \in Plans
    /\ named \subseteq Children
    /\ runs \in [Children -> 0..Chain]
    /\ open \in [Children -> BOOLEAN]
    /\ ended \in [Children -> {"none", "error", "done", "failed", "stopped"}]
    /\ stopped \subseteq Tasks
    /\ level \in {"L0", "L1", "L2"}
    /\ under \in [Children -> {"none", "L0", "L1", "L2"}]

AtMostMax == Cardinality(atSea) <= Max

\* No Task is sent out beyond the crews there may be: none is queued.
SeatsBounded == atSea \subseteq sent /\ Cardinality(sent) <= Max

DepsFirst == \A <<a, b>> \in Deps : runs[b] > 0 => status[a] = "done"

SailOnlyDispatched ==
    \A t \in Children : (t \in atSea \/ runs[t] > 0) => decision[t] = "dispatched"

\* Charter Article 1: what the autonomy level in force when a Task was decided does not cover, the
\* sovereign approves or has picked. (Stated from the levels' definitions, not from Free, so that a
\* wrong Free is caught.)
AskedFirst ==
    \A t \in Children :
        /\ decision[t] # "none" => under[t] # "none"
        /\ under[t] = "L0" /\ decision[t] = "dispatched" => t \in asked \cup named
        /\ under[t] = "L1" /\ decision[t] = "dispatched" /\ t \notin InVoyage =>
             t \in asked \cup named \/ (plans /\ t \in SameGoal)

\* Charter Article 1: a pick counts once, and nobody asks again about what it covers.
PickedNotAsked == \A t \in named : t \notin asked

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
        status[t] = (IF ended[t] = "done" THEN "done" ELSE "failed")

Invariants ==
    /\ TypeOK /\ AtMostMax /\ SeatsBounded /\ DepsFirst /\ SailOnlyDispatched /\ AskedFirst /\ PickedNotAsked
    /\ HeldForGood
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

\* Charter Article 1: without the sovereign's word a Task is decided only while their standing order
\* is in force, or if they picked it. (A crew sails only on a decided one: SailOnlyDispatched.)
NothingUnasked ==
    [][\A t \in Children :
        decision[t] = "none" /\ decision'[t] = "dispatched" =>
            word \/ level = "L2" \/ t \in named \/ (plans /\ t \in SameGoal /\ level = "L1")]_vars

\* What was said when P was started stays as it was, and only the sovereign's pick names a child:
\* one that is not decided, of work that is not stopped.
PicksStand ==
    [][ /\ plans' = plans /\ named \subseteq named'
        /\ \A t \in named' \ named : decision[t] = "none" /\ P \notin stopped ]_vars

RetryOnlyOnError ==
    [][\A t \in Children : runs'[t] > runs[t] /\ runs[t] > 0 => ended[t] = "error"]_vars

\* A stop is final: the Task starts no attempt and gets no crew any more, not on the next model, not
\* by a later dispatch, also after a crash.
StoppedStaysAshore ==
    [][ /\ stopped \subseteq stopped'
        /\ \A t \in stopped \ {P} : runs'[t] = runs[t] /\ (t \in atSea' => t \in atSea) ]_vars

\* Nothing more is sent for a stopped parent.
NoStartAfterStop ==
    [][\A t \in Children :
        P \in stopped /\ decision'[t] = "dispatched" => decision[t] = "dispatched"]_vars

\* Stopping one Task leaves the others at sea: a crew comes back only when its own work is over or
\* the process died.
OneStopStopsOne ==
    [][\A t \in atSea : t \notin atSea' => ~WorkLeft(t) \/ crashes' # crashes]_vars

\* Every crew comes back, every Task is decided, and every status settles to a finished one,
\* the parent's included.
Terminates == <>[](Quiet /\ \A t \in Tasks : status[t] \in Finished)
=============================================================================
