------------------------ MODULE ConversationAnswers ------------------------
(***************************************************************************)
(* Answering a crew's question in the conversation (Conversation.tla).     *)
(*                                                                         *)
(* A petition that waits shows in the talk with its options. The sovereign *)
(* may pick one, or go on typing. What they type may be meant as the       *)
(* answer, and Theseus cannot know: it then comes back on a card, to be    *)
(* sent as the answer or taken as talk. This module specifies:             *)
(*  - only a pick answers a petition: an option of the question, or "Send  *)
(*    it" on the card that holds the typed words (Article 1). Typing, on   *)
(*    its own, never does                                                  *)
(*  - words on a card are neither talk nor answer until the sovereign      *)
(*    settles it, and become exactly one of the two, or go back to the box *)
(*  - an answer is given once, whatever waits on a card                    *)
(*  - some questions are a yes or no that a program reads (the engine asks *)
(*    before it lets something happen). Typed words are never the verdict  *)
(*    there, in any language: the card offers the verdicts themselves, and *)
(*    the words only go along with the one that was picked                 *)
(*                                                                         *)
(* The card is not in the ledger: like a line still in the box, it is lost *)
(* with the process, and the petition stays open. Which words are held and *)
(* which go straight to talk is the bridge's choice, so both are allowed   *)
(* here in every state.                                                    *)
(***************************************************************************)
EXTENDS Conversation

VARIABLES held,   \* volatile: "none" | "card" | "box": where typed words wait for the sovereign
          by,     \* what answered the petition: "nothing" | "option" | "words"
          asks    \* what the petition takes: "words", or a "verdict"

answers == <<held, by, asks>>
all == <<vars, answers>>

AnswerInit == held = "none" /\ by = "nothing" /\ asks \in {"words", "verdict"}

\* A line typed while the petition waits comes back on a card. Nothing is said, nothing decided. When
\* it is a "yes" to a question that takes a verdict, "Approve" is lit there, which is no pick either
Hold ==
    /\ petition = "nobody" /\ held = "none"
    /\ held' = "card"
    /\ UNCHANGED <<vars, by, asks>>

\* The sovereign picks one of the question's options
PickOption ==
    /\ AnswerPetition
    /\ by' = "option"
    /\ UNCHANGED <<held, asks>>

\* "Send it": the words on the card are the answer, to a question that takes words
SendWords ==
    /\ held = "card" /\ asks = "words" /\ AnswerPetition
    /\ by' = "words" /\ held' = "none"
    /\ UNCHANGED asks

\* A verdict picked on the card that holds the typed words, which go along with it
PickVerdict ==
    /\ held = "card" /\ asks = "verdict" /\ AnswerPetition
    /\ by' = "option" /\ held' = "none"
    /\ UNCHANGED asks

\* "Just talking", or the sovereign simply goes on talking: the words are a message like any other
JustTalk ==
    /\ held = "card" /\ Say
    /\ held' = "none"
    /\ UNCHANGED <<by, asks>>

\* "Change it", or the question was answered meanwhile: the words go back to the box
TakeBack ==
    /\ held = "card"
    /\ held' = "box"
    /\ UNCHANGED <<vars, by, asks>>

\* A line in the box is sent again or cleared, as any line is
Retype ==
    /\ held = "box"
    /\ held' = "none"
    /\ UNCHANGED <<vars, by, asks>>

AnswerNext ==
    \/ (System \/ Say \/ \E t \in Tasks : Start(t) \/ NotYet(t) \/ Propose(t)) /\ UNCHANGED answers
    \/ Crash /\ held' = "none" /\ UNCHANGED <<by, asks>>
    \/ Hold \/ PickOption \/ SendWords \/ PickVerdict \/ JustTalk \/ TakeBack \/ Retype

AnswerSpec == Init /\ AnswerInit /\ [][AnswerNext]_all

---------------------------------------------------------------------------
(* Properties *)

AnswerTypeOK ==
    /\ held \in {"none", "card", "box"}
    /\ by \in {"nothing", "option", "words"}
    /\ asks \in {"words", "verdict"}

\* A petition is answered exactly when the sovereign picked something
AnsweredByAPick == (petition = "sovereign") = (by # "nothing")

\* Typed words are never taken for a yes or a no
WordsAreNoVerdict == asks = "verdict" => by # "words"

AnswerInvariants == AnswerTypeOK /\ AnsweredByAPick /\ WordsAreNoVerdict

\* Words that become talk, or that come back on a card, leave the petition as it was
WordsDecideNothing ==
    [][(log' # log \/ (held # "card" /\ held' = "card")) => petition' = petition]_all

\* Words leave their card as the answer, as talk, or back to the box; only a crash loses them
WordsAreSettled ==
    [][(held = "card" /\ held' # "card") =>
         \/ by' # "nothing" /\ log' = log
         \/ by' = by /\ Cardinality(Said(log')) = Cardinality(Said(log)) + 1
         \/ held' = "box"
         \/ crashes' = crashes + 1]_all

\* The answer is final
AnswerFinal == [][petition = "sovereign" => petition' = petition /\ by' = by]_all

=============================================================================
