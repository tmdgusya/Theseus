------------------------------ MODULE Genesis ------------------------------
(***************************************************************************)
(* Genesis: how a World gets its first Vision, Principle and Goal.         *)
(*                                                                         *)
(* The sovereign states a goal. Theseus asks a few questions, each of      *)
(* which may be skipped, and lays what it understood on one card. The      *)
(* sovereign may change a line of the card, may say whether it holds for   *)
(* everything done in the project or for this goal alone, and agrees to    *)
(* it. Only then is the World written, through Canon.tla and in one        *)
(* commit, and the first Task created. This module specifies:              *)
(*  - nothing is written and no work starts before the sovereign agrees    *)
(*    (Charter Article 1), and what is written is the card they saw        *)
(*  - what was skipped is never presented as settled (Article 5)           *)
(*  - what was said of the first goal alone binds no other work (Article 1)*)
(*  - a World edited by hand meanwhile is never overwritten (Article 1)    *)
(*  - a crash at any point loses no answer, writes no plank twice, leaves  *)
(*    no half of a World and starts the first Task once (Article 6)        *)
(*  - an agreement is carried out, also where a commit hook rewrites the   *)
(*    pages: what it made of them is not signed as the sovereign's words,  *)
(*    and they are told before the work starts (Article 5)                 *)
(*  - the World lives on a git branch and Genesis in the Ledger, which is  *)
(*    on none: another branch may lack the World, or have one a hand made, *)
(*    and the sovereign may switch at any moment. Genesis happens once,    *)
(*    and the first Task starts on a branch where the World is whole.      *)
(*                                                                         *)
(* Until the agreement the sovereign may take back the last answer, or start *)
(* over: then nothing is left of the goal but the record that it was        *)
(* dropped. A version of the card is never used twice, so a screen that     *)
(* still shows a card from before cannot agree to a later one.              *)
(*                                                                         *)
(* What is typed while the card is open is talk. It is not an event here:  *)
(* no action below takes it, so it cannot decide anything. GenesisTalk.tla *)
(* adds that talk, and the talk before there is a goal.                    *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS MaxCards,   \* versions of the card: one each time it is laid, and one per change to a line
          MaxCrashes,
          MaxSwitches

Who == 1   Why == 2   Rule == 3
Questions == 1..3                  \* asked in this order
Goal == 0                          \* the card's line for the first goal
Principle == 1   World == 2   Voyage == 3
Planks == 1..3
Branches == 1..2

VARIABLES stage,    \* "none" | "asking" | "card" | "agreed" | "launched" | "yielded"
          answers,  \* [Questions -> "none" | "given" | "skipped"]
          wide,     \* [Questions -> the answer holds for everything done in the project]
          card,     \* the version of the card laid last, 0 before there was one
          agreed,   \* the version agreed to, 0 before
          canons,   \* [Branches -> [Planks -> [by, card, vouched, tidied]]]. tidied: a hook changed
                    \* what was agreed to on its way into git
          branch,   \* the branch checked out
          home,     \* the branch the first Task was created on, 0 before
          tasks,    \* first Tasks created
          shown,    \* volatile: the version of the card on the sovereign's screen
          writer,   \* volatile: a process holds the pen (one at a time, by a file lock)
          crashes, switches,
          hooked,   \* git runs hooks or filters here that may change a page on its way (Canon.tla)
          told      \* the planks the sovereign was told of that a hook changed

canon == canons[branch]           \* what is on disk
git   == <<branch, switches, hooked>>

vars == <<stage, answers, wide, card, agreed, canons, branch, home, tasks, shown, writer, crashes, switches, hooked, told>>

Blank == [by |-> "none", card |-> 0, vouched |-> FALSE, tidied |-> FALSE]
Hand  == [by |-> "hand", card |-> 0, vouched |-> FALSE, tidied |-> FALSE]

Edited == canon[World].by = "hand"

\* Why the work matters is what the project is for, until the sovereign says otherwise. The rest is
\* about the first goal. (A goal stated before the card said so has every answer hold for all.)
WideAtFirst == [q \in Questions |-> q = Why]
ForAll(q) == answers[q] = "given" /\ wide[q]

\* No Principle is written for a rule that was skipped or that is about the first goal alone: the
\* page of the goal says that one
Needed == {p \in Planks : p = Principle => ForAll(Rule)}
\* A human's verification makes a plank stable. A Vision that nobody stated stays a draft.
Vouchable(p) == p = World => ForAll(Why)
\* What a hook made of a plank is nobody's word: it stands as it is, unsigned
SettledOn(b, p) == /\ canons[b][p].by = "genesis"
                   /\ Vouchable(p) /\ ~canons[b][p].tidied => canons[b][p].vouched
Settled(p) == SettledOn(branch, p)
Tidied == {p \in Needed : canon[p].tidied}

---------------------------------------------------------------------------
Init ==
    /\ stage = "none"
    /\ answers = [q \in Questions |-> "none"] /\ wide = WideAtFirst
    /\ card = 0 /\ agreed = 0
    /\ canons = [b \in Branches |-> [p \in Planks |-> Blank]]
    /\ branch = 1 /\ switches = 0 /\ home = 0
    /\ tasks = 0
    /\ shown = 0 /\ writer = FALSE /\ crashes = 0
    /\ hooked \in BOOLEAN /\ told = {}

\* The sovereign states a goal, in a project where no branch has a World yet
Begin ==
    /\ stage = "none" /\ \A b \in Branches : canons[b][World].by = "none"
    /\ stage' = "asking"
    /\ UNCHANGED <<answers, wide, card, agreed, canons, tasks, shown, writer, crashes, home, told, git>>

Last(q) == \A r \in Questions : r # q => answers[r] # "none"

\* The question that is open gets an answer, or is skipped. After the last one comes the card.
Answer(q, how) ==
    /\ stage = "asking" /\ answers[q] = "none" /\ (Last(q) => card < MaxCards)
    /\ \A r \in Questions : r < q => answers[r] # "none"
    /\ answers' = [answers EXCEPT ![q] = how]
    /\ IF Last(q)
         THEN stage' = "card" /\ card' = card + 1
         ELSE UNCHANGED <<stage, card>>
    /\ UNCHANGED <<wide, agreed, canons, tasks, shown, writer, crashes, home, told, git>>

\* The sovereign takes back the answer they gave last: its question is open again
StepBack ==
    /\ stage \in {"asking", "card"}
    /\ \E q \in Questions :
          /\ answers[q] # "none" /\ \A r \in Questions : r > q => answers[r] = "none"
          /\ answers' = [answers EXCEPT ![q] = "none"]
          /\ wide' = [wide EXCEPT ![q] = WideAtFirst[q]]
    /\ stage' = "asking"
    /\ UNCHANGED <<card, agreed, canons, tasks, shown, writer, crashes, home, told, git>>

\* That was not the goal: the sovereign drops it, and may state another
StartOver ==
    /\ stage \in {"asking", "card"}
    /\ stage' = "none" /\ answers' = [q \in Questions |-> "none"] /\ wide' = WideAtFirst
    /\ UNCHANGED <<card, agreed, canons, tasks, shown, writer, crashes, home, told, git>>

\* The card as it now stands reaches the screen
Show ==
    /\ stage = "card" /\ shown # card
    /\ shown' = card
    /\ UNCHANGED <<stage, answers, wide, card, agreed, canons, tasks, writer, crashes, home, told, git>>

\* The sovereign changes a line, here or on another screen: the card is a new version
Edit(l) ==
    /\ stage = "card" /\ card < MaxCards
    /\ card' = card + 1
    /\ answers' = IF l = Goal THEN answers ELSE [answers EXCEPT ![l] = "given"]
    /\ UNCHANGED <<stage, wide, agreed, canons, tasks, shown, writer, crashes, home, told, git>>

\* The sovereign says that an answer holds for this goal alone, or for everything done here
Hold(q) ==
    /\ stage = "card" /\ card < MaxCards /\ answers[q] = "given"
    /\ card' = card + 1
    /\ wide' = [wide EXCEPT ![q] = ~@]
    /\ UNCHANGED <<stage, answers, agreed, canons, tasks, shown, writer, crashes, home, told, git>>

\* The sovereign agrees to the version on their screen; an older one is refused
Agree ==
    /\ stage = "card" /\ shown = card
    /\ stage' = "agreed" /\ agreed' = card
    /\ UNCHANGED <<answers, wide, card, canons, tasks, shown, writer, crashes, home, told, git>>

\* The sovereign writes the World by hand, at any moment until Genesis is over
HandEdit ==
    /\ stage \notin {"launched", "yielded"} /\ ~Edited
    /\ canons' = [canons EXCEPT ![branch][World] = Hand]
    /\ UNCHANGED <<stage, answers, wide, card, agreed, tasks, shown, writer, crashes, home, told, git>>

\* A process takes the pen, for the first time or after a crash
Take ==
    /\ stage = "agreed" /\ ~writer
    /\ writer' = TRUE
    /\ UNCHANGED <<stage, answers, wide, card, agreed, canons, tasks, shown, crashes, home, told, git>>

\* Canon.tla: Propose by the Captain, Approve by the human who agreed, Inscribe and Verify by the
\* same human, for every plank that is missing. One agreement is one commit: a crash before it
\* leaves files that nobody committed, which the next writer puts back. Where a hook may change a
\* page, the human's name does not go in with it: it waits for `Vouch`, when what git has is seen.
Write ==
    /\ writer /\ ~Edited /\ tasks = 0
    /\ \E p \in Needed : canon[p].by = "none"
    /\ \E changed \in IF hooked THEN SUBSET {p \in Needed : canon[p].by = "none"} ELSE {{}} :
          canons' = [canons EXCEPT ![branch] = [p \in Planks |->
              IF p \in Needed /\ canon[p].by = "none"
                THEN [by |-> "genesis", card |-> card, vouched |-> Vouchable(p) /\ ~hooked,
                      tidied |-> p \in changed]
                ELSE canon[p]]]
    /\ UNCHANGED <<stage, answers, wide, card, agreed, tasks, shown, writer, crashes, home, told, git>>

\* Canon.tla: Verify, a commit of its own for each plank that reads as it was agreed to, in their
\* order. Where a hook changes the plank in that commit, the verification is taken back
Vouch ==
    /\ writer /\ ~Edited /\ tasks = 0
    /\ \A p \in Needed : canon[p].by = "genesis"
    /\ \E p \in Needed :
          /\ ~Settled(p) /\ \A q \in Needed : q < p => Settled(q)
          /\ \E changed \in IF hooked THEN BOOLEAN ELSE {FALSE} :
                canons' = [canons EXCEPT ![branch][p].vouched = ~changed,
                                         ![branch][p].tidied = changed]
    /\ UNCHANGED <<stage, answers, wide, card, agreed, tasks, shown, writer, crashes, home, told, git>>

\* The sovereign is told what a hook made of the planks they agreed to
Tell ==
    /\ writer /\ ~Edited /\ tasks = 0
    /\ \A p \in Needed : Settled(p)
    /\ told # Tidied /\ told' = Tidied
    /\ UNCHANGED <<stage, answers, wide, card, agreed, canons, tasks, shown, writer, crashes, home, git>>

\* The first Task, once the World stands. That a hook changed a page is no reason not to start:
\* the sovereign agreed to the work
CreateTask ==
    /\ writer /\ ~Edited /\ tasks = 0
    /\ \A p \in Needed : Settled(p)
    /\ told = Tidied
    /\ tasks' = tasks + 1 /\ home' = branch
    /\ UNCHANGED <<stage, answers, wide, card, agreed, canons, shown, writer, crashes, told, git>>

\* A Task that is already there is the first Task: a crash may come between the two
Launch ==
    /\ writer /\ tasks > 0
    /\ stage' = "launched" /\ writer' = FALSE
    /\ UNCHANGED <<answers, wide, card, agreed, canons, tasks, shown, crashes, home, told, git>>

\* The World was written by hand: theirs stands, and Genesis is over
Yield ==
    /\ stage \in {"asking", "card", "agreed"} /\ Edited /\ tasks = 0
    /\ stage = "agreed" => writer
    /\ stage' = "yielded" /\ writer' = FALSE
    /\ UNCHANGED <<answers, wide, card, agreed, canons, tasks, shown, crashes, home, told, git>>

\* The process dies, or git fails and it puts the pen down: what was committed stays
Crash ==
    /\ stage \notin {"none", "launched", "yielded"} /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1
    /\ shown' = 0 /\ writer' = FALSE
    /\ UNCHANGED <<stage, answers, wide, card, agreed, canons, tasks, home, told, git>>

\* The sovereign checks out the other branch: the World there is another one, or none. The Ledger
\* stays as it is.
Switch ==
    /\ switches < MaxSwitches
    /\ switches' = switches + 1 /\ branch' = 3 - branch
    /\ UNCHANGED <<stage, answers, wide, card, agreed, canons, home, tasks, shown, writer, crashes, told, hooked>>

Work == Take \/ Write \/ Vouch \/ Tell \/ CreateTask \/ Launch \/ Yield

Next ==
    \/ Begin \/ StepBack \/ StartOver \/ Show \/ Agree \/ HandEdit \/ Crash \/ Switch \/ Work
    \/ \E q \in Questions, how \in {"given", "skipped"} : Answer(q, how)
    \/ \E l \in Questions \cup {Goal} : Edit(l)
    \/ \E q \in Questions : Hold(q)

\* Nothing obliges the sovereign to answer or to agree
Spec == Init /\ [][Next]_vars /\ WF_vars(Work)

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ stage \in {"none", "asking", "card", "agreed", "launched", "yielded"}
    /\ answers \in [Questions -> {"none", "given", "skipped"}]
    /\ wide \in [Questions -> BOOLEAN]
    /\ card \in 0..MaxCards /\ agreed \in 0..MaxCards /\ shown \in 0..MaxCards
    /\ canons \in [Branches -> [Planks ->
          [by : {"none", "genesis", "hand"}, card : 0..MaxCards, vouched : BOOLEAN,
           tidied : BOOLEAN]]]
    /\ told \in SUBSET Planks
    /\ branch \in Branches /\ switches \in 0..MaxSwitches /\ home \in {0} \cup Branches
    /\ hooked \in BOOLEAN /\ tasks \in Nat /\ writer \in BOOLEAN /\ crashes \in 0..MaxCrashes

\* Article 1: the World and the work wait for the sovereign
NothingBeforeAgreement ==
    /\ (\E b \in Branches, p \in Planks : canons[b][p].by = "genesis") => agreed > 0
    /\ tasks > 0 => agreed > 0

\* Article 1: what is written is the version agreed to, and it no longer changes
WrittenIsWhatWasAgreed ==
    /\ \A b \in Branches, p \in Planks : canons[b][p].by = "genesis" => canons[b][p].card = agreed
    /\ agreed > 0 => agreed = card

\* Article 5: what a hook made of a page is not signed as the sovereign's words
NoNameUnderAHooksWords ==
    \A b \in Branches, p \in Planks : canons[b][p].tidied => hooked /\ ~canons[b][p].vouched

\* Article 5: what was skipped is not written as if it were settled
SkippedIsNotSettled ==
    \A b \in Branches :
        /\ canons[b][World].vouched => answers[Why] = "given"
        /\ canons[b][Principle].by = "genesis" => answers[Rule] = "given"

\* Article 1: a rule for everything done here is one the sovereign saw and agreed to as such
OneGoalBindsNoOther ==
    \A b \in Branches :
        /\ canons[b][World].vouched => wide[Why]
        /\ canons[b][Principle].by = "genesis" => wide[Rule]

\* Article 6: there is no half of a World, on any branch, at any moment. Where a hook may change a
\* page, only the human's name on it may be missing still
WholeOrNothing ==
    \A b \in Branches : canons[b][World].by # "hand" =>
        \/ \A p \in Planks : canons[b][p].by = "none"
        \/ \A p \in Needed : SettledOn(b, p)
        \/ hooked /\ \A p \in Needed : canons[b][p].by = "genesis"

\* Article 5: a name goes in with a page only where nothing can change the page on the way
NoNameUnseen ==
    [][\A b \in Branches, p \in Planks :
          hooked /\ canons[b][p].by = "none" => ~canons'[b][p].vouched]_vars

AskedInOrder ==
    \A q, r \in Questions : (r < q /\ answers[q] # "none") => answers[r] # "none"

OneFirstTask == tasks <= 1

\* Before a goal is stated, or once it was dropped, nothing stands and nothing is decided
NoGoalIsNothing ==
    stage = "none" => /\ agreed = 0 /\ tasks = 0
                      /\ wide = WideAtFirst
                      /\ \A q \in Questions : answers[q] = "none"

LaunchedIsWhole ==
    stage = "launched" => tasks = 1 /\ \A p \in Needed \ {World} : SettledOn(home, p)

Invariants == TypeOK /\ NothingBeforeAgreement /\ WrittenIsWhatWasAgreed
              /\ SkippedIsNotSettled /\ OneGoalBindsNoOther /\ WholeOrNothing /\ AskedInOrder /\ OneFirstTask /\ NoGoalIsNothing /\ LaunchedIsWhole
              /\ NoNameUnderAHooksWords

\* Article 1: the sovereign agrees only to what is on their screen
AgreedWasShown == [][agreed' # agreed => shown = card]_vars

\* Article 1: the sovereign's own hand is never overwritten
HandIsKept ==
    [][\A b \in Branches : canons[b][World].by = "hand" => canons'[b] = canons[b]]_vars

\* Article 6: a plank is written once and vouched for once, across crashes
PlanksAreKept ==
    [][\A b \in Branches, p \in Planks : canons[b][p].by = "genesis" =>
          \/ canons'[b][p].by = "hand"
          \/ canons'[b][p].by = "genesis" /\ (canons[b][p].vouched => canons'[b][p].vouched)]_vars

\* Article 2: work starts in a World that stands, so that it has a goal to serve
WorkAfterWorld ==
    [][tasks' # tasks => \A p \in Needed : Settled(p)]_vars

\* Article 5: work never starts on pages that a hook changed without a word about it
ToldBeforeWork == [][tasks' # tasks => told = Tidied]_vars

\* A finished Genesis stays finished: a branch without the World asks nothing again
OverIsOver ==
    [][(stage \in {"launched", "yielded"}) => (stage' = stage /\ tasks' = tasks)]_vars

\* One project, one World: no second one is begun while any branch has it
BegunWhereNoneIs ==
    [][(stage = "none" /\ stage' = "asking") =>
          (\A b \in Branches : canons[b][World].by = "none")]_vars

\* No answer is lost: only the sovereign takes one back
AnswersAreKept ==
    [][(\E q \in Questions : answers[q] # "none" /\ answers'[q] = "none")
          => StepBack \/ StartOver]_vars

\* A version of the card is one text for good
VersionIsOneCard ==
    [][(stage' = "card" /\ <<stage, answers, wide>>' # <<stage, answers, wide>>) => card' > card]_vars

\* Article 1: an agreement gives way to the sovereign's own hand alone, never to what a hook did
OnlyAHandStopsIt ==
    [][(stage # "yielded" /\ stage' = "yielded") => canon[World].by = "hand"]_vars

\* An agreement is carried out, unless the sovereign's own hand came first
AgreementIsCarriedOut == (stage = "agreed") ~> (stage \in {"launched", "yielded"})

=============================================================================
