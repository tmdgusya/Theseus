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
(* the ledger, and needs no word for it: the work was started once. Each   *)
(* decision is kept with what it was for: a word, a pick, or the standing  *)
(* order. The next dispatch decides more only for a word that sent out     *)
(* what was cut off; a pick speaks for its own parts and no others. The    *)
(* sovereign may stop a dispatched Task while work is left on it, whether  *)
(* or not a crew is at it: that is written down first, and then its crew   *)
(* is aborted (AgentLoop's Abort). They may stop the parent while its      *)
(* children go on: a child not sent yet is then declined.                  *)
(* They may stop everything at once (StopAll). That is one sentence:       *)
(* nothing goes on until they say so. It covers the crews at sea, the work *)
(* that waits for a seat, for a model or for their answer, and what was    *)
(* started and not sent yet: what they picked, what P's card promised,     *)
(* and what their word or their standing order would have sent next.       *)
(* Work that had begun is stopped; the rest waits to be started anew.      *)
(* The sovereign asks for a dispatcher (a word), or their standing order   *)
(* sends one (yolo, which decides at L2 while it stands). Or they picked   *)
(* P's parts: with P itself, on a card that said that it starts what it    *)
(* plans, or later, on a card that named them (Parts.tla). Such a pick     *)
(* sends those parts and no others, and nobody asks about them again.      *)
(* A part they pick may wait for one that ended undone: stopped, failed,   *)
(* or held for another. Then that one is on the card with it, and the pick *)
(* starts it again (`AgainWith`): a new Task takes its place, and whatever *)
(* waited for the old one waits for the new. In this model it keeps its    *)
(* number and `again` counts. Nothing about the Task that ended changes.   *)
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
(*  - what they pick on a card can start: nothing it waits for has ended   *)
(*    undone or is being stopped (PickedCanStart; Article 1)               *)
(*  - only that pick starts work again, none that is done or under way     *)
(*    (AgainByPick)                                                        *)
(*  - a retry follows only a provider failure, within the chain, and       *)
(*    nothing settles a Task while one is due (RetryOnlyOnError,           *)
(*    AttemptsBounded, SailingIsActive)                                    *)
(*  - a parent is done only when all its children are (ParentHonest;       *)
(*    Charter Article 5)                                                   *)
(*  - a Task the sovereign stopped starts no attempt and gets no crew any  *)
(*    more, also after a crash, and nothing more is sent for a stopped     *)
(*    parent; the others sail on (StoppedStaysAshore, NoStartAfterStop,    *)
(*    OneStopStopsOne; Article 1)                                          *)
(*  - once they stopped everything, nothing is sent and no crew sets out   *)
(*    but for what they said since, also after a crash and in every mode   *)
(*    (NothingUnsaid; Article 1)                                           *)
(*  - no run ends as stopped unless they stopped it, and the Task settles  *)
(*    as done only if its crew reported done before the abort reached it   *)
(*    (StoppedBySovereign, StoppedHonest; Articles 1, 5)                   *)
(* Liveness: every crew comes back and every status settles (Terminates).  *)
(*                                                                         *)
(* Action names match the crew events 1:1 (TaskDecided, CrewStart,        *)
(* RunStart, Stop, CrewEnd, TaskSettled); RunEnd is the loop's AgentEnd,   *)
(* Answer is `theseus answer`, Stop is `theseus stop` or `/stop` on the    *)
(* bridge, StopAll is `/stop all` there, Crash is the process dying.       *)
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
          MaxStops,   \* Tasks the sovereign may stop
          MaxHalts,   \* times they may stop everything
          MaxAgain    \* times a child may be started again

\* The model's dependencies (a cfg file cannot write tuples): 3 waits for 2.
MCDeps == {<<2, 3>>}
\* The same for DispatchAgain: 2 and 3 wait for 1, 4 waits for 2.
MCDepsAgain == {<<1, 2>>, <<1, 3>>, <<2, 4>>}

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
          word,      \* the sovereign asked for the dispatcher, and it is not done with that
          order,     \* their standing order is in force
          heard,     \* children decided while a word stood that still does, as the ledger holds it
          plans,     \* the card P was started from said that it starts what it plans
          named,     \* children the sovereign started from a card that named them
          picked,    \* children sent under a pick, as the ledger holds it
          again,     \* [Children -> how often it was started again]
          halts,     \* how often everything was stopped
          said       \* the children the sovereign spoke for since they last stopped everything, with
                     \* a word, a pick, an answer or a standing order (history)

vars == <<status, decision, asked, sent, atSea, runs, open, ended, stopped, crashes, level, under,
          changes, word, order, heard, plans, named, again, picked, halts, said>>
picks == <<plans, named, again>>
words == <<word, order, heard, picks, picked, halts, said>>
levels == <<level, under, changes, words>>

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
MayDecide(t) == word \/ order \/ Covered(t)

\* A crew can take one more Task at once.
SeatFree == Cardinality(sent) < Max

\* A dispatcher is there because of a word, unless a standing order or a pick can send one.
Senders == IF Orders THEN BOOLEAN ELSE {TRUE}

\* Work that begins again if nobody says otherwise: a crew is at it, or it waits for a seat, for a
\* model, or for the sovereign's answer.
UnderWay == {t \in Children : decision[t] = "dispatched" /\ WorkLeft(t)}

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
    /\ order = FALSE
    /\ heard = {}
    /\ plans \in Plans
    /\ named = {}
    /\ again = [t \in Children |-> 0]
    /\ picked = {}
    /\ halts = 0
    /\ said = IF word THEN Children ELSE IF plans THEN SameGoal ELSE {}

\* The sovereign sets the autonomy level, with a standing order (yolo) or without one. What was
\* decided stays; the next decision follows it.
SetLevel(v, o) ==
    /\ changes < MaxChanges /\ <<v, o>> # <<level, order>>
    /\ o => v = "L2" /\ Orders
    /\ level' = v /\ order' = o
    /\ changes' = changes + 1
    /\ said' = IF o THEN Children ELSE said
    /\ UNCHANGED <<status, decision, asked, sent, atSea, runs, open, ended, stopped, crashes, under,
                   word, heard, picks, picked, halts>>

\* `/dispatch`, or `theseus dispatch`.
Word ==
    /\ ~word
    /\ word' = TRUE
    /\ said' = Children
    /\ UNCHANGED <<status, decision, asked, sent, atSea, runs, open, ended, stopped, crashes, level,
                   under, changes, order, heard, picks, picked, halts>>

Undone(t) == status[t] \in Finished \ {"done"}

\* Its crew is about to come back: whether it is done nobody knows yet.
Stopping(t) == t \in stopped /\ status[t] \notin Finished

\* What a pick of the children S starts again: whatever they wait for that ended undone, what those
\* wait for, and the ones that were held because of any of them, which would stay held for a cause
\* that is gone.
RECURSIVE Grown(_)
Grown(S) ==
    LET more == {a \in Children \ S :
                   /\ Undone(a)
                   /\ \/ \E t \in S : a \in DepsOf(t)
                      \/ decision[a] = "held" /\ DepsOf(a) \cap S # {} } IN
    IF more = {} THEN S ELSE Grown(S \cup more)
AgainWith(S) == Grown(S) \ S

\* The sovereign starts the children a card names, with one pick. It shows those that nobody has
\* decided and that no pick covers, with what has to start again before them; one that came after it
\* was drawn is not among them. While something they wait for is being stopped it offers nothing.
StartParts(S) ==
    LET R == AgainWith(S) IN
    /\ Cards /\ P \notin stopped
    /\ S # {} /\ \A t \in S : decision[t] = "none" /\ ~Covered(t)
    /\ \A t \in S \cup R : \A a \in DepsOf(t) : ~Stopping(a)
    /\ \A t \in R : again[t] < MaxAgain
    /\ named' = named \cup S \cup R
    /\ said' = said \cup S \cup R
    /\ again' = [t \in Children |-> IF t \in R THEN again[t] + 1 ELSE again[t]]
    /\ status' = [t \in Tasks |-> IF t \in R THEN "proposed" ELSE status[t]]
    /\ decision' = [t \in Children |-> IF t \in R THEN "none" ELSE decision[t]]
    /\ under' = [t \in Children |-> IF t \in R THEN "none" ELSE under[t]]
    /\ runs' = [t \in Children |-> IF t \in R THEN 0 ELSE runs[t]]
    /\ ended' = [t \in Children |-> IF t \in R THEN "none" ELSE ended[t]]
    /\ asked' = asked \ R /\ picked' = picked \ R /\ heard' = heard \ R /\ stopped' = stopped \ R
    /\ UNCHANGED <<sent, atSea, open, crashes, level, changes, word, order, plans, halts>>

\* A child of a stopped parent is not sent, whatever it waits for: the sovereign's word stands.
DeclinedWithParent(t) ==
    /\ P \in stopped
    /\ decision[t] = "none"
    /\ decision' = [decision EXCEPT ![t] = "declined"]
    /\ status' = [status EXCEPT ![t] = "blocked"]
    /\ under' = [under EXCEPT ![t] = level]
    /\ UNCHANGED <<asked, sent, atSea, runs, open, ended, stopped, crashes, level, changes, words>>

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
          /\ UNCHANGED <<asked, sent, picked>>
       \/ /\ \A a \in DepsOf(t) : status[a] = "done"
          /\ \/ /\ Free(t)
                /\ decision' = [decision EXCEPT ![t] = "dispatched"]
                /\ SeatFree
                /\ sent' = sent \cup {t}
                /\ status' = [status EXCEPT ![t] = "active"]
                /\ picked' = IF Covered(t) THEN picked \cup {t} ELSE picked
                /\ UNCHANGED asked
             \/ /\ ~Free(t)
                /\ decision' = [decision EXCEPT ![t] = "asked"]
                /\ asked' = asked \cup {t}
                /\ UNCHANGED <<status, sent, picked>>
             \/ /\ decision' = [decision EXCEPT ![t] = "held"]    \* no independent provider
                /\ status' = [status EXCEPT ![t] = "blocked"]
                /\ UNCHANGED <<asked, sent, picked>>
    /\ under' = [under EXCEPT ![t] = level]
    /\ heard' = IF word THEN heard \cup {t} ELSE heard
    /\ UNCHANGED <<atSea, runs, open, ended, stopped, crashes, level, changes, word, order, picks, halts, said>>

TaskDecided(t) == DecidedOnItsOwn(t) \/ DeclinedWithParent(t)

\* The sovereign answers the gate's petition; the next dispatch reads the answer, once a crew can
\* go. It is a word for that Task alone. Stopping the parent answers it too: declined.
Answer(t) ==
    /\ decision[t] = "asked"
    /\ \/ /\ P \notin stopped
          /\ SeatFree
          /\ sent' = sent \cup {t}
          /\ said' = said \cup {t}
          /\ decision' = [decision EXCEPT ![t] = "dispatched"]
          /\ status' = [status EXCEPT ![t] = "active"]
       \/ /\ decision' = [decision EXCEPT ![t] = "declined"]
          /\ status' = [status EXCEPT ![t] = "blocked"]
          /\ UNCHANGED <<sent, said>>
    /\ heard' = IF word THEN heard \cup {t} ELSE heard
    /\ UNCHANGED <<asked, atSea, runs, open, ended, stopped, crashes, level, under, changes, word, order,
                   picks, picked, halts>>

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

\* The sovereign stops everything: nothing goes on until they say so. Work under way is stopped, also
\* where no crew is at it. What was to be sent next loses what it would have been sent for: the
\* word, the picks, what P's card promised, and the standing order, with which its mode ends. A
\* child nobody has decided stays so and can be started anew, and a question about one still stands:
\* a yes to it is their word for that child.
StopAll ==
    /\ halts < MaxHalts
    /\ halts' = halts + 1
    /\ stopped' = stopped \cup UnderWay
    /\ sent' = sent \ (UnderWay \ atSea)
    /\ word' = FALSE /\ heard' = {}
    /\ order' = FALSE /\ level' = IF order THEN "L1" ELSE level
    /\ plans' = FALSE /\ named' = {}
    /\ said' = {}
    /\ UNCHANGED <<status, decision, asked, atSea, runs, open, ended, crashes, under, changes, again, picked>>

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
\* goes on with what was cut off. It decides more under the sovereign's word only where the ledger
\* says that the word sent out, or asked about, something that is not at its end. That it was cut off
\* tells nothing: a crew may have been out because of a pick or an order.
Crash ==
    /\ crashes < MaxCrashes
    /\ sent # {}
    /\ sent' = {}
    /\ atSea' = {}
    /\ crashes' = crashes + 1
    /\ word' = \E t \in heard : decision[t] = "asked" \/ (t \in UnderWay /\ t \notin stopped)
    /\ UNCHANGED <<status, decision, asked, runs, open, ended, stopped, level, under, changes, order, heard,
                   picks, picked, halts, said>>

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
    \/ StopAll
    \/ \E v \in {"L0", "L1", "L2"}, o \in BOOLEAN : SetLevel(v, o)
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
    /\ {word, order, plans} \subseteq BOOLEAN /\ (order => level = "L2")
    /\ {heard, named, picked, said} \subseteq SUBSET Children
    /\ halts \in 0..MaxHalts
    /\ again \in [Children -> 0..MaxAgain]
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
        /\ under[t] = "L0" /\ decision[t] = "dispatched" => t \in asked \cup picked
        /\ under[t] = "L1" /\ decision[t] = "dispatched" /\ t \notin InVoyage => t \in asked \cup picked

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

\* The same Task before and after a step, not the one that took its place.
Same(t) == again'[t] = again[t]

DecidedOnce ==
    [][\A t \in Children :
        decision[t] \in {"dispatched", "held", "declined"} /\ Same(t) => decision'[t] = decision[t]]_vars

\* A decision keeps the level it was made under, and only the sovereign's step changes the level.
LevelStands ==
    [][ /\ \A t \in Children : under[t] # "none" /\ Same(t) => under'[t] = under[t]
        /\ \A t \in Children : under'[t] # under[t] /\ Same(t) => under'[t] = level
        /\ <<level', order'>> # <<level, order>> =>
             StopAll \/ \E v \in {"L0", "L1", "L2"}, o \in BOOLEAN : SetLevel(v, o) ]_vars

\* Charter Article 1: without the sovereign's word a Task is decided only while their standing order
\* is in force, or if they picked it. (A crew sails only on a decided one: SailOnlyDispatched.) What
\* the ledger calls picked was picked.
NothingUnasked ==
    [][\A t \in Children :
        LET byPick == t \in named \/ (plans /\ t \in SameGoal /\ level # "L0") IN
        /\ decision[t] = "none" /\ decision'[t] = "dispatched" => word \/ order \/ byPick
        /\ t \in picked' \ picked => byPick ]_vars

\* Charter Article 1: nothing is sent and no crew sets out but for what the sovereign spoke for
\* since they last stopped everything: with a word, a pick, an answer, or a standing order. No
\* process that dies turns a pick into a word.
NothingUnsaid ==
    [][\A t \in Children :
        (decision[t] # "dispatched" /\ decision'[t] = "dispatched")
            \/ t \in atSea' \ atSea \/ runs'[t] > runs[t]
        => t \in said']_vars

\* What was said when P was started stays as it was, and only the sovereign's pick names a child:
\* one that is not decided, of work that is not stopped. Only stopping everything takes that back.
PicksStand ==
    [][ /\ halts' = halts => plans' = plans /\ named \subseteq named'
        /\ \A t \in named' \ named : decision'[t] = "none" /\ (Same(t) => decision[t] = "none")
        /\ named' \ named # {} => P \notin stopped ]_vars

\* Charter Article 1: what they pick can start. Nothing it waits for has ended undone, or is being
\* stopped, so nobody answers them that it will not be done. What happens to it later is another
\* matter.
PickedCanStart ==
    [][\A t \in Children : t \in named' \ named \/ ~Same(t) =>
        \A a \in DepsOf(t) :
            /\ status'[a] \in Finished => status'[a] = "done"
            /\ a \in stopped' => status'[a] = "done" ]_vars

\* Only a pick starts a child again, once, and none that is done or that may still be.
AgainByPick ==
    [][\A t \in Children : ~Same(t) =>
        /\ again'[t] = again[t] + 1 /\ t \in named' /\ t \in said'
        /\ status[t] \in Finished \ {"done"} /\ t \notin sent /\ ~open[t] ]_vars

RetryOnlyOnError ==
    [][\A t \in Children : runs'[t] > runs[t] /\ runs[t] > 0 => ended[t] = "error"]_vars

\* A stop is final: the Task starts no attempt and gets no crew any more, not on the next model, not
\* by a later dispatch, also after a crash.
StoppedStaysAshore ==
    [][ /\ P \in stopped => P \in stopped'
        /\ \A t \in stopped \ {P} : Same(t) =>
             t \in stopped' /\ runs'[t] = runs[t] /\ (t \in atSea' => t \in atSea) ]_vars

\* Nothing more is sent for a stopped parent.
NoStartAfterStop ==
    [][\A t \in Children :
        P \in stopped => Same(t) /\ (decision'[t] = "dispatched" => decision[t] = "dispatched")]_vars

\* Stopping one Task leaves the others at sea: a crew comes back only when its own work is over or
\* the process died.
OneStopStopsOne ==
    [][\A t \in atSea : t \notin atSea' => ~WorkLeft(t) \/ crashes' # crashes]_vars

\* Every crew comes back, every Task is decided, and every status settles to a finished one,
\* the parent's included.
Terminates == <>[](Quiet /\ \A t \in Tasks : status[t] \in Finished)
=============================================================================
