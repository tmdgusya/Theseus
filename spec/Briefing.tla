------------------------------ MODULE Briefing ------------------------------
(***************************************************************************)
(* What was agreed reaches the work (Conversation.tla, Dispatch.tla).      *)
(*                                                                         *)
(* Work is offered with a brief: conditions the sovereign said, in their   *)
(* own words, and what Theseus added. Its card shows both, apart. That is  *)
(* all a crew is told of the talk, so this module specifies:               *)
(*  - every run of started work is told the brief its card showed,         *)
(*    unchanged: also after a crash, on another model, and when the work   *)
(*    is tried again (Articles 1 and 3)                                    *)
(*  - what is told as the sovereign's words is what they said (Article 1), *)
(*    and the whole sentence of it: "push to main" is no line of a brief   *)
(*    when they said "Never push to main", nor when it is an item of a     *)
(*    list under "Never do these:" (a list counts as one sentence)         *)
(*  - the parts a crew splits its work into inherit the brief. What the    *)
(*    crew adds for a part is told as the crew's (Articles 2 and 5)        *)
(*  - what is said after the offer changes nothing about it: other terms   *)
(*    are another offer. What is said to the crew itself, while it works,  *)
(*    is in Words.tla, and what is passed on to it from the talk in        *)
(*    PassedOn.tla. It may also read the talk, as background that changes  *)
(*    nothing here (TalkBehind.tla)                                        *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Words,       \* sentences the sovereign may say
    Notes,       \* conditions Theseus, or a crew that splits its work, may add
    Tasks,       \* numbered in the order they are made
    MaxRuns,     \* runs of one Task, counting every crash and every failed model
    MaxCrashes

ASSUME Tasks \subseteq Nat \ {0}

NoTask == 0
Nothing == [said |-> {}, added |-> {}]

VARIABLES
    spoken,    \* ledger: what the sovereign has said so far
    state,     \* ledger: state[t]: "none" | "offered" | "started" | "ended"
    brief,     \* ledger: what was written down with t itself. Append-only
    tries,     \* ledger: tries[t]: the ended Task that t tries again
    part,      \* ledger: part[t]: the Task whose crew split t off
    aboard,    \* volatile: Tasks with a run at work
    runs,      \* every run that began: [task, n, said, added, planned], as it was told
    shown,     \* history: shown[t]: the brief on the card when the work was started
    crashes

vars == <<spoken, state, brief, tries, part, aboard, runs, shown, crashes>>

\* What may be quoted of a sentence: all of it, or a part, which may say the opposite
Lines == [of : Words, whole : BOOLEAN]
Of(lines) == {q.of : q \in lines}
Whole(lines) == {[of |-> w, whole |-> TRUE] : w \in Of(lines)}

Briefs == [said : SUBSET Lines, added : SUBSET Notes]
Unused(t) == state[t] = "none" /\ \A u \in Tasks : u < t => state[u] # "none"
RunsOf(t) == {r \in runs : r.task = t}

\* What the ledger holds for t: its own brief, or that of the work it tries again or is part of
RECURSIVE Agreed(_)
Agreed(t) == CASE tries[t] # NoTask -> Agreed(tries[t])
               [] part[t] # NoTask -> Agreed(part[t])
               [] OTHER -> brief[t]

\* What the crews above t, and its own planner, added on the way down
RECURSIVE Planned(_)
Planned(t) == CASE tries[t] # NoTask -> Planned(tries[t])
                [] part[t] # NoTask -> Planned(part[t]) \cup brief[t].added
                [] OTHER -> {}

---------------------------------------------------------------------------
Init ==
    /\ spoken = {} /\ aboard = {} /\ runs = {} /\ crashes = 0
    /\ state = [t \in Tasks |-> "none"]
    /\ brief = [t \in Tasks |-> Nothing] /\ shown = [t \in Tasks |-> Nothing]
    /\ tries = [t \in Tasks |-> NoTask] /\ part = [t \in Tasks |-> NoTask]

\* The sovereign says something, before, while and after work is offered
Say(w) ==
    /\ w \notin spoken
    /\ spoken' = spoken \cup {w}
    /\ UNCHANGED <<state, brief, tries, part, aboard, runs, shown, crashes>>

\* Theseus offers work. A quote of what nobody said is refused, and one of a part is written down as
\* the whole sentence, once
Offer(t, b) ==
    /\ Unused(t) /\ Of(b.said) \subseteq spoken
    /\ state' = [state EXCEPT ![t] = "offered"]
    /\ brief' = [brief EXCEPT ![t] = [b EXCEPT !.said = Whole(b.said)]]
    /\ UNCHANGED <<spoken, tries, part, aboard, runs, shown, crashes>>

\* The sovereign starts what the card shows, or their standing order does
Start(t) ==
    /\ state[t] = "offered"
    /\ state' = [state EXCEPT ![t] = "started"]
    /\ shown' = [shown EXCEPT ![t] = Agreed(t)]
    /\ UNCHANGED <<spoken, brief, tries, part, aboard, runs, crashes>>

\* A run begins: the first, one after a failed model, or one that goes on after a crash. It is
\* told what the ledger holds
Sail(t) ==
    /\ state[t] = "started" /\ t \notin aboard /\ Cardinality(RunsOf(t)) < MaxRuns
    /\ aboard' = aboard \cup {t}
    /\ runs' = runs \cup {[task |-> t, n |-> Cardinality(RunsOf(t)) + 1,
                           said |-> Agreed(t).said, added |-> Agreed(t).added,
                           planned |-> Planned(t)]}
    /\ UNCHANGED <<spoken, state, brief, tries, part, shown, crashes>>

\* The model failed: the Task goes on with the next one
RunFails(t) ==
    /\ t \in aboard
    /\ aboard' = aboard \ {t}
    /\ UNCHANGED <<spoken, state, brief, tries, part, runs, shown, crashes>>

End(t) ==
    /\ t \in aboard
    /\ aboard' = aboard \ {t}
    /\ state' = [state EXCEPT ![t] = "ended"]
    /\ UNCHANGED <<spoken, brief, tries, part, runs, shown, crashes>>

\* A crew splits off a part, and may add to its brief. A crew quotes nobody: it was not in the
\* talk. Who sends the part's crew is Dispatch.tla's
Split(t, u, notes) ==
    /\ t \in aboard /\ Unused(u)
    /\ state' = [state EXCEPT ![u] = "started"]
    /\ part' = [part EXCEPT ![u] = t]
    /\ brief' = [brief EXCEPT ![u] = [said |-> {}, added |-> notes]]
    /\ shown' = [shown EXCEPT ![u] = shown[t]]
    /\ UNCHANGED <<spoken, tries, aboard, runs, crashes>>

\* The sovereign has ended work tried again, from the same card
Again(t, u) ==
    /\ state[t] = "ended" /\ Unused(u) /\ part[t] = NoTask
    /\ \A v \in Tasks : tries[v] # t
    /\ state' = [state EXCEPT ![u] = "started"]
    /\ tries' = [tries EXCEPT ![u] = t]
    /\ shown' = [shown EXCEPT ![u] = shown[t]]
    /\ UNCHANGED <<spoken, brief, part, aboard, runs, crashes>>

Crash ==
    /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1 /\ aboard' = {}
    /\ UNCHANGED <<spoken, state, brief, tries, part, runs, shown>>

Next ==
    \/ \E w \in Words : Say(w)
    \/ \E t \in Tasks : Start(t) \/ Sail(t) \/ RunFails(t) \/ End(t)
    \/ \E t \in Tasks, b \in Briefs : Offer(t, b)
    \/ \E t, u \in Tasks : Again(t, u) \/ \E notes \in SUBSET Notes : Split(t, u, notes)
    \/ Crash

Spec == Init /\ [][Next]_vars

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ spoken \subseteq Words /\ aboard \subseteq Tasks /\ crashes \in 0..MaxCrashes
    /\ state \in [Tasks -> {"none", "offered", "started", "ended"}]
    /\ brief \in [Tasks -> Briefs] /\ shown \in [Tasks -> Briefs]
    /\ tries \in [Tasks -> Tasks \cup {NoTask}] /\ part \in [Tasks -> Tasks \cup {NoTask}]
    /\ runs \subseteq [task : Tasks, n : 1..MaxRuns, said : SUBSET Lines,
                       added : SUBSET Notes, planned : SUBSET Notes]

\* Every run was told the brief that the card showed when the work was started: all of it, nothing
\* else, and whose words are whose
AgreedIsTold ==
    \A r \in runs : r.said = shown[r.task].said /\ r.added = shown[r.task].added

\* Article 1: nothing is told as the sovereign's words that they did not say
OnlyTheirWords == \A r \in runs : Of(r.said) \subseteq spoken

\* No card shows, and no run is told, a proper part of a sentence as what they said
NothingClipped ==
    /\ \A t \in Tasks : \A q \in brief[t].said : q.whole
    /\ \A r \in runs : \A q \in r.said : q.whole

\* A part is told what the crew that split it off added, and that it was the crew's
PlanIsTold ==
    \A r \in runs : part[r.task] # NoTask => brief[r.task].added \subseteq r.planned

Invariants == TypeOK /\ AgreedIsTold /\ OnlyTheirWords /\ NothingClipped /\ PlanIsTold

\* Article 3: what an offer said is never changed
BriefIsFinal ==
    [][\A t \in Tasks : state[t] # "none" => brief'[t] = brief[t]]_vars

=============================================================================
