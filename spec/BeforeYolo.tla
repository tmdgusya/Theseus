----------------------------- MODULE BeforeYolo -----------------------------
(***************************************************************************)
(* The question before yolo.  Shift+Tab goes to the next autonomy mode at    *)
(* once, but yolo starts work by itself, so there the key only asks.  This   *)
(* is one bridge: its mode, the question, and the box somebody may be        *)
(* writing in.  What a mode does is in Conversation.tla (SetMode, and        *)
(* StandingOrder.tla); here is only how a key press gets to one.             *)
(*                                                                         *)
(* Charter Article 1 (the sovereign decides): yolo is entered by a pick on  *)
(* a question that was on the screen long enough to be read, or by whoever   *)
(* names it.  A pick is Enter with "Switch to yolo" lit; to light it is no   *)
(* pick.                                                                    *)
(***************************************************************************)
EXTENDS Naturals

Modes == {"ask", "pilot", "auto", "yolo"}
After(m) == CASE m = "ask" -> "pilot" [] m = "pilot" -> "auto"
              [] m = "auto" -> "yolo" [] m = "yolo" -> "ask"

VARIABLES
    mode,      \* the autonomy mode in force
    asking,    \* the question: "none", "new" (nobody can have read it yet), "read"
    lit,       \* what Enter would pick: "none", "yes", "no"
    box,       \* what is in the box: nothing, some "draft", or a bare "yes"
    spoken,    \* the words in the box were begun while the question stood
    sent,      \* what was sent out of the box
    just,      \* it was answered a moment ago: a second Enter is meant for it too
    by         \* who chose the mode in force: its "name", Shift+Tab ("key"), a "pick"

vars == <<mode, asking, lit, box, spoken, sent, just, by>>

Init ==
    \* --autonomy, or the user's own configuration, may have named any of them
    /\ mode \in Modes
    /\ asking = "none" /\ lit = "none"
    /\ box = "" /\ spoken = FALSE /\ sent = {}
    /\ just = FALSE /\ by = "name"

Close == asking' = "none" /\ lit' = "none"

\* The next mode; before yolo the question, and from the question on to the mode after yolo
ShiftTab ==
    /\ IF asking # "none"
         THEN mode' = After("yolo") /\ by' = "key" /\ Close
         ELSE IF After(mode) = "yolo"
                THEN asking' = "new" /\ lit' = "none" /\ UNCHANGED <<mode, by>>
                ELSE mode' = After(mode) /\ by' = "key" /\ UNCHANGED <<asking, lit>>
    /\ spoken' = (spoken /\ asking' = "none")
    /\ UNCHANGED <<box, sent, just>>

\* All of it was on the screen for as long as somebody needs to react to it
Read ==
    /\ asking = "new"
    /\ asking' = "read"
    /\ UNCHANGED <<mode, by, lit, box, spoken, sent, just>>

\* An arrow; whoever presses it may not have seen the question yet
Light(l) ==
    /\ asking # "none"
    /\ lit' = l
    /\ UNCHANGED <<mode, by, asking, box, spoken, sent, just>>

\* Enter on the question.  Before it was read, or with nothing lit, Enter does nothing
Answer ==
    /\ asking = "read" /\ lit # "none"
    /\ IF lit = "yes" THEN mode' = "yolo" /\ by' = "pick" ELSE UNCHANGED <<mode, by>>
    /\ Close
    /\ just' = TRUE
    /\ UNCHANGED <<box, spoken, sent>>

\* Time goes on after an answer
Later ==
    /\ just /\ just' = FALSE
    /\ UNCHANGED <<mode, by, asking, lit, box, spoken, sent>>

\* Enter with no question open sends what is in the box.  A "yes" begun under the question was an
\* answer to it: it stands there again with its button lit, and nothing is picked yet
Send ==
    /\ asking = "none" /\ ~just /\ box # ""
    /\ IF box = "yes" /\ spoken /\ After(mode) = "yolo"
         THEN asking' = "new" /\ lit' = "yes" /\ sent' = sent
         ELSE sent' = sent \cup {box} /\ UNCHANGED <<asking, lit>>
    /\ box' = "" /\ spoken' = FALSE
    /\ UNCHANGED <<mode, by, just>>

Esc ==
    /\ asking # "none"
    /\ Close
    /\ UNCHANGED <<mode, by, box, spoken, sent, just>>

\* Whoever types or pastes goes on with the box, and the question gives way
Write(w) ==
    /\ box' = IF box = "" THEN w ELSE "draft"
    /\ spoken' = IF box = "" THEN asking # "none" ELSE spoken /\ asking = "none"
    /\ Close
    /\ UNCHANGED <<mode, by, sent, just>>

Clear ==
    /\ box # "" /\ box' = "" /\ spoken' = FALSE
    /\ Close
    /\ UNCHANGED <<mode, by, sent, just>>

\* /autonomy, or a card in the talk that offers the mode: it says which one, and is not asked again
Name(m) ==
    /\ m # mode
    /\ mode' = m /\ by' = "name"
    /\ Close
    /\ UNCHANGED <<box, spoken, sent, just>>

Next ==
    \/ ShiftTab \/ Read \/ Answer \/ Later \/ Send \/ Esc \/ Clear
    \/ \E l \in {"yes", "no"} : Light(l)
    \/ \E w \in {"draft", "yes"} : Write(w)
    \/ \E m \in Modes : Name(m)

\* Nothing obliges anybody to press a key
Spec == Init /\ [][Next]_vars

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ mode \in Modes
    /\ asking \in {"none", "new", "read"}
    /\ lit \in {"none", "yes", "no"}
    /\ box \in {"", "draft", "yes"}
    /\ sent \subseteq {"draft", "yes"}
    /\ spoken \in BOOLEAN /\ just \in BOOLEAN
    /\ by \in {"name", "key", "pick"}

\* The question stands only before yolo, and nothing is lit without it (Article 1)
AsksBeforeYolo == asking # "none" => After(mode) = "yolo"
LitIsAsked == lit # "none" => asking # "none"

\* Article 1: yolo is entered by a pick on the question that could be read, or by its name.  A
\* question that comes up has not been read, also when a "yes" brought it back
NoKeyEntersYolo == mode = "yolo" => by # "key"
OnlyByAPick ==
    [][mode # "yolo" /\ mode' = "yolo" /\ by' = "pick" => asking = "read" /\ lit = "yes"]_vars
ComesUnread == [][asking = "none" => asking' # "read"]_vars

\* The way round never ends at the question: the key goes on from it, past yolo
NeverStuck ==
    asking # "none" => ENABLED (ShiftTab /\ mode' = After("yolo") /\ asking' = "none")

\* Esc and "Not now" leave the mode as it was
LeftAsItWas == [][Esc \/ (Answer /\ lit = "no") => mode' = mode]_vars

\* What is in the box stays there, whatever becomes of the question, and Enter on it sends nothing
DraftStays ==
    [][ShiftTab \/ Read \/ Answer \/ Esc \/ (\E l \in {"yes", "no"} : Light(l))
        \/ (\E m \in Modes : Name(m)) => UNCHANGED <<box, sent>>]_vars
NothingSentByHabit == [][sent' # sent => asking = "none" /\ ~just]_vars
=============================================================================
