------------------------------ MODULE Genesis ------------------------------
(***************************************************************************)
(* Genesis: how a World gets its first Vision, Principle and Goal.         *)
(*                                                                         *)
(* The sovereign states a goal. Theseus asks a few questions, each of      *)
(* which may be skipped, and lays what it understood on one card. The      *)
(* sovereign may change a line of the card, and agrees to it. Only then is *)
(* the World written, plank by plank through Canon.tla, and the first Task *)
(* created. This module specifies:                                         *)
(*  - nothing is written and no work starts before the sovereign agrees    *)
(*    (Charter Article 1), and what is written is the card they saw        *)
(*  - what was skipped is never presented as settled (Article 5)           *)
(*  - a World edited by hand meanwhile is never overwritten (Article 1)    *)
(*  - a crash at any point loses no answer, writes no plank twice and      *)
(*    starts the first Task once (Article 6)                               *)
(*  - an agreement is carried out                                          *)
(*                                                                         *)
(* What is typed while the card is open is talk. It is not an event here:  *)
(* no action below takes it, so it cannot decide anything.                 *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS MaxCards,   \* versions of the card: one, and one more per changed line
          MaxCrashes

Who == 1   Why == 2   Rule == 3
Questions == 1..3                  \* asked in this order
Goal == 0                          \* the card's line for the first goal
Principle == 1   World == 2   Voyage == 3
Planks == 1..3                     \* written in this order

VARIABLES stage,    \* "none" | "asking" | "card" | "agreed" | "launched" | "yielded"
          answers,  \* [Questions -> "none" | "given" | "skipped"]
          card,     \* the version of the card, 0 before there is one
          agreed,   \* the version agreed to, 0 before
          canon,    \* [Planks -> [by, card, vouched]]
          tasks,    \* first Tasks created
          shown,    \* volatile: the version of the card on the sovereign's screen
          writer,   \* volatile: a process holds the pen (one at a time, by a file lock)
          crashes

vars == <<stage, answers, card, agreed, canon, tasks, shown, writer, crashes>>

Blank == [by |-> "none", card |-> 0, vouched |-> FALSE]
Hand  == [by |-> "hand", card |-> 0, vouched |-> FALSE]

Edited == canon[World].by = "hand"

\* No Principle is written for a rule that was skipped
Needed == {p \in Planks : p = Principle => answers[Rule] = "given"}
\* A human's verification makes a plank stable. A Vision that was skipped stays a draft.
Vouchable(p) == p = World => answers[Why] = "given"
Settled(p) == canon[p].by = "genesis" /\ (Vouchable(p) => canon[p].vouched)
Next1(p) == /\ p \in Needed /\ ~Settled(p)
            /\ \A q \in Needed : q < p => Settled(q)

---------------------------------------------------------------------------
Init ==
    /\ stage = "none"
    /\ answers = [q \in Questions |-> "none"]
    /\ card = 0 /\ agreed = 0
    /\ canon = [p \in Planks |-> Blank]
    /\ tasks = 0
    /\ shown = 0 /\ writer = FALSE /\ crashes = 0

\* The sovereign states a goal, in a World that nobody has written yet
Begin ==
    /\ stage = "none" /\ ~Edited
    /\ stage' = "asking"
    /\ UNCHANGED <<answers, card, agreed, canon, tasks, shown, writer, crashes>>

\* The question that is open gets an answer, or is skipped. After the last one comes the card.
Answer(q, how) ==
    /\ stage = "asking" /\ answers[q] = "none"
    /\ \A r \in Questions : r < q => answers[r] # "none"
    /\ answers' = [answers EXCEPT ![q] = how]
    /\ IF \A r \in Questions : r # q => answers[r] # "none"
         THEN stage' = "card" /\ card' = 1
         ELSE UNCHANGED <<stage, card>>
    /\ UNCHANGED <<agreed, canon, tasks, shown, writer, crashes>>

\* The card as it now stands reaches the screen
Show ==
    /\ stage = "card" /\ shown # card
    /\ shown' = card
    /\ UNCHANGED <<stage, answers, card, agreed, canon, tasks, writer, crashes>>

\* The sovereign changes a line, here or on another screen: the card is a new version
Edit(l) ==
    /\ stage = "card" /\ card < MaxCards
    /\ card' = card + 1
    /\ answers' = IF l = Goal THEN answers ELSE [answers EXCEPT ![l] = "given"]
    /\ UNCHANGED <<stage, agreed, canon, tasks, shown, writer, crashes>>

\* The sovereign agrees to the version on their screen; an older one is refused
Agree ==
    /\ stage = "card" /\ shown = card
    /\ stage' = "agreed" /\ agreed' = card
    /\ UNCHANGED <<answers, card, canon, tasks, shown, writer, crashes>>

\* The sovereign writes the World by hand, at any moment until Genesis is over
HandEdit ==
    /\ stage \notin {"launched", "yielded"} /\ ~Edited
    /\ canon' = [canon EXCEPT ![World] = Hand]
    /\ UNCHANGED <<stage, answers, card, agreed, tasks, shown, writer, crashes>>

\* A process takes the pen, for the first time or after a crash
Take ==
    /\ stage = "agreed" /\ ~writer
    /\ writer' = TRUE
    /\ UNCHANGED <<stage, answers, card, agreed, canon, tasks, shown, crashes>>

\* Canon.tla: Propose by the Captain, Approve by the human who agreed, Inscribe
Write(p) ==
    /\ writer /\ ~Edited /\ tasks = 0
    /\ Next1(p) /\ canon[p].by = "none"
    /\ canon' = [canon EXCEPT ![p] = [by |-> "genesis", card |-> card, vouched |-> FALSE]]
    /\ UNCHANGED <<stage, answers, card, agreed, tasks, shown, writer, crashes>>

\* Canon.tla: Verify by the human who agreed
Vouch(p) ==
    /\ writer /\ ~Edited /\ tasks = 0
    /\ Next1(p) /\ canon[p].by = "genesis"
    /\ canon' = [canon EXCEPT ![p].vouched = TRUE]
    /\ UNCHANGED <<stage, answers, card, agreed, tasks, shown, writer, crashes>>

\* The first Task, once the World stands
CreateTask ==
    /\ writer /\ ~Edited /\ tasks = 0
    /\ \A p \in Needed : Settled(p)
    /\ tasks' = tasks + 1
    /\ UNCHANGED <<stage, answers, card, agreed, canon, shown, writer, crashes>>

\* A Task that is already there is the first Task: a crash may come between the two
Launch ==
    /\ writer /\ tasks > 0
    /\ stage' = "launched" /\ writer' = FALSE
    /\ UNCHANGED <<answers, card, agreed, canon, tasks, shown, crashes>>

\* The World was written by hand: theirs stands, and Genesis is over
Yield ==
    /\ stage \in {"asking", "card", "agreed"} /\ Edited /\ tasks = 0
    /\ stage = "agreed" => writer
    /\ stage' = "yielded" /\ writer' = FALSE
    /\ UNCHANGED <<answers, card, agreed, canon, tasks, shown, crashes>>

\* The process dies, or git fails and it puts the pen down: what was committed stays
Crash ==
    /\ stage \notin {"none", "launched", "yielded"} /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1
    /\ shown' = 0 /\ writer' = FALSE
    /\ UNCHANGED <<stage, answers, card, agreed, canon, tasks>>

Work == \/ Take \/ CreateTask \/ Launch \/ Yield
        \/ \E p \in Planks : Write(p) \/ Vouch(p)

Next ==
    \/ Begin \/ Show \/ Agree \/ HandEdit \/ Crash \/ Work
    \/ \E q \in Questions, how \in {"given", "skipped"} : Answer(q, how)
    \/ \E l \in Questions \cup {Goal} : Edit(l)

\* Nothing obliges the sovereign to answer or to agree
Spec == Init /\ [][Next]_vars /\ WF_vars(Work)

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ stage \in {"none", "asking", "card", "agreed", "launched", "yielded"}
    /\ answers \in [Questions -> {"none", "given", "skipped"}]
    /\ card \in 0..MaxCards /\ agreed \in 0..MaxCards /\ shown \in 0..MaxCards
    /\ canon \in [Planks -> [by : {"none", "genesis", "hand"}, card : 0..MaxCards, vouched : BOOLEAN]]
    /\ tasks \in Nat /\ writer \in BOOLEAN /\ crashes \in 0..MaxCrashes

\* Article 1: the World and the work wait for the sovereign
NothingBeforeAgreement ==
    /\ (\E p \in Planks : canon[p].by = "genesis") => agreed > 0
    /\ tasks > 0 => agreed > 0

\* Article 1: what is written is the version agreed to, and it no longer changes
WrittenIsWhatWasAgreed ==
    /\ \A p \in Planks : canon[p].by = "genesis" => canon[p].card = agreed
    /\ agreed > 0 => agreed = card

\* Article 5: what was skipped is not written as if it were settled
SkippedIsNotSettled ==
    /\ canon[World].vouched => answers[Why] = "given"
    /\ canon[Principle].by = "genesis" => answers[Rule] = "given"

AskedInOrder ==
    \A q, r \in Questions : (r < q /\ answers[q] # "none") => answers[r] # "none"

OneFirstTask == tasks <= 1

LaunchedIsWhole ==
    stage = "launched" => tasks = 1 /\ \A p \in Needed \ {World} : Settled(p)

Invariants == TypeOK /\ NothingBeforeAgreement /\ WrittenIsWhatWasAgreed
              /\ SkippedIsNotSettled /\ AskedInOrder /\ OneFirstTask /\ LaunchedIsWhole

\* Article 1: the sovereign agrees only to what is on their screen
AgreedWasShown == [][agreed' # agreed => shown = card]_vars

\* Article 1: the sovereign's own hand is never overwritten
HandIsKept == [][Edited => canon' = canon]_vars

\* Article 6: a plank is written once and vouched for once, across crashes
PlanksAreKept ==
    [][\A p \in Planks : canon[p].by = "genesis" =>
          \/ canon'[p].by = "hand"
          \/ canon'[p].by = "genesis" /\ (canon[p].vouched => canon'[p].vouched)]_vars

\* Article 2: work starts in a World that stands, so that it has a goal to serve
WorkAfterWorld ==
    [][tasks' # tasks => \A p \in Needed : Settled(p)]_vars

\* No answer is lost
AnswersAreKept ==
    [][\A q \in Questions : answers[q] # "none" => answers'[q] # "none"]_vars

\* An agreement is carried out, unless the sovereign's own hand came first
AgreementIsCarriedOut == (stage = "agreed") ~> (stage \in {"launched", "yielded"})

=============================================================================
