---------------------------- MODULE GenesisTalk ----------------------------
(***************************************************************************)
(* Genesis.tla with the talk around it: what the sovereign asks and is     *)
(* answered in a project that has no World yet.                            *)
(*                                                                         *)
(* A model may answer before there is a World. It reads the project, and   *)
(* the one thing it can do towards work is to put a goal on a card. This   *)
(* module specifies:                                                       *)
(*  - opening a project writes nothing. The ledger is made with the first  *)
(*    thing the sovereign says or starts (Charter Article 1)               *)
(*  - no model is called without a ledger to record and count it in        *)
(*    (Article 3)                                                          *)
(*  - talk writes no World, starts no work and settles nothing about the   *)
(*    first goal: that begins with the sovereign's own words for it, or    *)
(*    with their pick of a card that an answer put there (Articles 1, 2)   *)
(*  - the talk is one, before and after the World is made: nothing said is *)
(*    lost, and the first Task belongs to it (Articles 2, 6)               *)
(***************************************************************************)
EXTENDS Genesis

CONSTANTS MaxSaid    \* messages the sovereign says

VARIABLES ledger,    \* the ledger is there
          said,      \* messages said, answered in order
          answered,  \* how many of them are settled
          calls,     \* how many model calls the ledger holds: one an answer
          card0,     \* the goal an answer put on a card: "none" | "open" | "picked"
          begun,     \* what the goal that stands was begun by: "nobody" | "words" | "pick"
          talkOf     \* how much of the talk the first Task's conversation held when it was created

talk == <<ledger, said, answered, calls, card0, begun, talkOf>>
all == <<vars, talk>>

NoWorldAnywhere == \A b \in Branches : canons[b][World].by = "none"
\* Nothing is said here while only another branch has the World: the sovereign is told where it is
Here == NoWorldAnywhere \/ canon[World].by # "none"

InitTalk ==
    /\ Init
    /\ ledger = FALSE /\ said = 0 /\ answered = 0 /\ calls = 0
    /\ card0 = "none" /\ begun = "nobody" /\ talkOf = 0

\* The sovereign says something that is no goal: a question, or "just talking". With the first one
\* the ledger is made. Also while the questions of a first goal are open, and after it is over
SayTalk ==
    /\ said < MaxSaid /\ Here
    /\ said' = said + 1 /\ ledger' = TRUE
    /\ UNCHANGED <<vars, answered, calls, card0, begun, talkOf>>

\* A model answers the oldest message that waits. Before there is a World or a goal it may put one
\* on a card, in the place of a card from before
AnswerTalk ==
    /\ ledger /\ answered < said
    /\ answered' = answered + 1 /\ calls' = calls + 1
    /\ card0' \in {card0} \cup IF stage = "none" /\ NoWorldAnywhere THEN {"open"} ELSE {}
    /\ UNCHANGED <<vars, ledger, said, begun, talkOf>>

\* The sovereign states a goal in words of their own
BeginByWords ==
    /\ Begin
    /\ begun' = "words" /\ ledger' = TRUE
    /\ UNCHANGED <<said, answered, calls, card0, talkOf>>

\* The sovereign picks the goal on the card: its questions come, as with one they typed
BeginByPick ==
    /\ card0 = "open" /\ Begin
    /\ card0' = "picked" /\ begun' = "pick"
    /\ UNCHANGED <<ledger, said, answered, calls, talkOf>>

DropGoal ==
    /\ StartOver
    /\ begun' = "nobody"
    /\ UNCHANGED <<ledger, said, answered, calls, card0, talkOf>>

\* The first Task is created in the conversation that is there
CreateInTalk ==
    /\ CreateTask
    /\ talkOf' = said
    /\ UNCHANGED <<ledger, said, answered, calls, card0, begun>>

Else ==
    /\ \/ StepBack \/ Show \/ Agree \/ HandEdit \/ Crash \/ Switch \/ Take \/ Launch \/ Yield
       \/ Write \/ Vouch \/ Tell \/ (\E q \in Questions : Hold(q))
       \/ \E q \in Questions, how \in {"given", "skipped"} : Answer(q, how)
       \/ \E l \in Questions \cup {Goal} : Edit(l)
    /\ UNCHANGED talk

NextTalk == SayTalk \/ AnswerTalk \/ BeginByWords \/ BeginByPick \/ DropGoal \/ CreateInTalk \/ Else

WorkTalk == \/ CreateInTalk
            \/ (Take \/ Launch \/ Yield \/ Write \/ Vouch \/ Tell) /\ UNCHANGED talk

SpecTalk == InitTalk /\ [][NextTalk]_all /\ WF_all(WorkTalk) /\ WF_all(AnswerTalk)

---------------------------------------------------------------------------
(* Properties *)

TypeOKTalk ==
    /\ ledger \in BOOLEAN /\ said \in 0..MaxSaid /\ answered \in 0..said /\ talkOf \in 0..said
    /\ card0 \in {"none", "open", "picked"} /\ begun \in {"nobody", "words", "pick"}

\* Article 3: every call is on record, and whatever is on record has a ledger to be in
EveryCallIsCounted == calls = answered /\ (calls > 0 => ledger)

\* Article 1: whatever stands was put there after the sovereign spoke
NothingUnspoken == (said > 0 \/ stage # "none" \/ tasks > 0) => ledger

\* Article 1: a goal that stands is the sovereign's own words, or a card they picked
GoalIsTheirs ==
    /\ (stage \notin {"none", "yielded"}) => begun # "nobody"
    /\ begun = "pick" => card0 # "none"

InvariantsTalk == Invariants /\ TypeOKTalk /\ EveryCallIsCounted /\ NothingUnspoken /\ GoalIsTheirs

\* Article 1: the ledger comes with something the sovereign said or started, never by itself
OpeningWritesNothing ==
    /\ ~ledger
    /\ [][ledger' # ledger => said' > said \/ (stage = "none" /\ stage' = "asking")]_all

\* Article 1: talk changes nothing but the talk
TalkOnlyTalks == [][(said' # said \/ answered' # answered) => UNCHANGED vars]_all

\* Article 6: nothing of the talk is lost, over a crash, a dropped goal and the World being made
TalkIsKept == [][/\ said' >= said /\ answered' >= answered /\ calls' >= calls
                 /\ ledger => ledger']_all

\* Article 2: the first Task belongs to the talk that led to it
WorkInTheTalk == [][tasks' # tasks => talkOf' = said]_all

\* What was said is answered
NothingUnanswered == []<>(answered = said)

=============================================================================
