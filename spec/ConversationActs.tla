-------------------------- MODULE ConversationActs --------------------------
(***************************************************************************)
(* What the bridge can do, offered in a conversation (Conversation.tla).   *)
(*                                                                         *)
(* The sovereign may ask in plain words for something the bridge does: let *)
(* Theseus dream, send crews, stop one, change a setting. Theseus can only *)
(* offer it, on a card. This module specifies:                             *)
(*  - an offered act takes effect only after the sovereign chose it, and   *)
(*    no setting, working without asking included, changes that: a model   *)
(*    that could run its own offer could raise its own autonomy (Charter   *)
(*    Articles 1 and 8)                                                    *)
(*  - a choice is on record before anything is done, is carried out once   *)
(*    at most, also across a crash, and what came of it is recorded        *)
(*  - an act that makes no sense any more, or whose place a later answer's *)
(*    offer took, cannot be chosen (Article 5)                             *)
(*                                                                         *)
(* Opening a view is not an act here: it changes nothing, in the World, in *)
(* the ledger or in how the ship runs.                                     *)
(***************************************************************************)
EXTENDS Conversation

CONSTANT Acts  \* the acts Theseus may offer

VARIABLES act,     \* act[a]: "none" | "offered" | "declined" | "chosen" | "done"
          asked,   \* asked[a]: the message whose reply offered a, 0 before
          moot,    \* offered acts that make no sense any more: the Task ended, it is so already
          picks,   \* append-only: what the sovereign chose, declined, and what came of it
          ran,     \* ran[a]: how often a took effect
          yolo,    \* the ship works without asking; any value, and never a reason to run an act
          hand     \* volatile: chosen acts a process is carrying out

acts == <<act, asked, moot, picks, ran, yolo, hand>>
all == <<vars, acts>>

Pick(kind, a) == [kind |-> kind, act |-> a]
Picked(kind, a) == {i \in 1..Len(picks) : picks[i] = Pick(kind, a)}

ActInit ==
    /\ act = [a \in Acts |-> "none"]
    /\ asked = [a \in Acts |-> 0]
    /\ moot = {}
    /\ picks = <<>>
    /\ ran = [a \in Acts |-> 0]
    /\ yolo \in BOOLEAN
    /\ hand = {}

\* While answering, Theseus offers an act. Nothing happens yet
OfferAct(a) ==
    /\ talking # "nobody" /\ Answering # {} /\ act[a] = "none"
    /\ act' = [act EXCEPT ![a] = "offered"]
    /\ asked' = [asked EXCEPT ![a] = CHOOSE i \in Answering : TRUE]
    /\ UNCHANGED <<vars, moot, picks, ran, yolo, hand>>

\* The offer of a later answer takes the place of those before it
Passed(a) == \E b \in Acts : asked[b] > asked[a]

\* The world moves on, for whatever reason, and an offered act makes no sense any more
Outlive(a) ==
    /\ act[a] = "offered" /\ a \notin moot
    /\ moot' = moot \cup {a}
    /\ UNCHANGED <<vars, act, asked, picks, ran, yolo, hand>>

\* The sovereign chooses it: on record before anything is done
Choose(a) ==
    /\ act[a] = "offered" /\ a \notin moot /\ ~Passed(a)
    /\ act' = [act EXCEPT ![a] = "chosen"]
    /\ picks' = Append(picks, Pick("chosen", a))
    /\ hand' = hand \cup {a}
    /\ UNCHANGED <<vars, asked, moot, ran, yolo>>

\* The sovereign says not now, which closes the offer; asked again, Theseus offers it anew
Decline(a) ==
    /\ act[a] = "offered" /\ ~Passed(a)
    /\ act' = [act EXCEPT ![a] = "declined"]
    /\ picks' = Append(picks, Pick("declined", a))
    /\ UNCHANGED <<vars, asked, moot, ran, yolo, hand>>

\* The bridge carries out what was chosen, as if the sovereign had typed the command
CarryOut(a) ==
    /\ a \in hand /\ ran[a] = 0
    /\ ran' = [ran EXCEPT ![a] = @ + 1]
    /\ UNCHANGED <<vars, act, asked, moot, picks, yolo, hand>>

\* What came of it goes on record. After a crash before this the act stays "chosen": it is not
\* done again, and the bridge says that it does not know how it went
Tell(a) ==
    /\ a \in hand /\ ran[a] = 1
    /\ act' = [act EXCEPT ![a] = "done"]
    /\ picks' = Append(picks, Pick("done", a))
    /\ hand' = hand \ {a}
    /\ UNCHANGED <<vars, asked, moot, ran, yolo>>

ActNext ==
    \/ Next /\ ~Crash /\ UNCHANGED acts
    \/ Crash /\ hand' = {} /\ UNCHANGED <<act, asked, moot, picks, ran, yolo>>
    \/ \E a \in Acts :
         OfferAct(a) \/ Outlive(a) \/ Choose(a) \/ Decline(a) \/ CarryOut(a) \/ Tell(a)

ActSpec ==
    /\ Init /\ ActInit /\ [][ActNext]_all
    /\ \A a \in Acts : WF_all(CarryOut(a)) /\ WF_all(Tell(a))

---------------------------------------------------------------------------
(* Properties *)

ActTypeOK ==
    /\ \A a \in Acts : act[a] \in {"none", "offered", "declined", "chosen", "done"}
    /\ \A i \in 1..Len(picks) : picks[i].kind \in {"chosen", "declined", "done"}
    /\ hand \subseteq Acts

\* Nothing takes effect because Theseus offered it, at any setting: the sovereign's choice is on
\* record first (Articles 1 and 8)
NothingRunsUnasked == \A a \in Acts : ran[a] > 0 => Picked("chosen", a) # {}

\* One decision about each offer, carried out at most once; what is declined never is
DecidedAndRunOnce ==
    \A a \in Acts :
      /\ ran[a] <= 1
      /\ Cardinality(Picked("chosen", a) \cup Picked("declined", a)) <= 1

\* What came of a choice is told once, after it, and only if it was done
OutcomeIsTrue ==
    \A a \in Acts :
      /\ Cardinality(Picked("done", a)) = IF act[a] = "done" THEN 1 ELSE 0
      /\ act[a] = "done" => ran[a] = 1
      /\ \A i \in Picked("done", a) : \E j \in Picked("chosen", a) : j < i

\* An offered act leads back to the message that was being answered (Article 2)
ActIsTraced ==
    \A a \in Acts : act[a] # "none" => asked[a] \in Said(log) /\ reply[asked[a]] # "none"

ActInvariants == ActTypeOK /\ NothingRunsUnasked /\ DecidedAndRunOnce /\ OutcomeIsTrue /\ ActIsTraced

\* What makes no sense any more, or whose place a later offer took, is not chosen
OnlyLiveIsChosen ==
    [][\A a \in Acts : (act[a] = "offered" /\ act'[a] = "chosen") => a \notin moot /\ ~Passed(a)]_all

PicksAppendOnly ==
    [][ /\ Len(picks) <= Len(picks')
        /\ SubSeq(picks', 1, Len(picks)) = picks ]_all

\* A choice is carried out and told, unless the process dies on the way
ChoiceComesBack == \A a \in Acts : (a \in hand) ~> (a \notin hand)

=============================================================================
