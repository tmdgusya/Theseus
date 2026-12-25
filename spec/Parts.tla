------------------------------- MODULE Parts -------------------------------
(***************************************************************************)
(* Work that splits, on the bridge: what a pick on a card covers.          *)
(*                                                                         *)
(* The sovereign starts a piece of work from its card. Its crew may split  *)
(* it into parts. If the card said "and starts what it plans", that pick   *)
(* covers them, as far as they serve the same goal and are the work's own  *)
(* parts, not parts of parts. The parts no pick covers wait on one card,   *)
(* which names them all and starts them with one pick.                     *)
(*                                                                         *)
(* What the ledger keeps of a pick is what the screen showed: the crew may *)
(* propose a part, or the sovereign change the mode in another window,     *)
(* between the moment a card is drawn and the key. Dispatch.tla sends the  *)
(* crews of the parts that are covered (`plans`, `named` there), and has   *)
(* the stops, seats and crashes.                                           *)
(*                                                                         *)
(* A pick holds until the sovereign stops everything (StopAll). The parts  *)
(* that had not started then wait on their card again, those that a pick   *)
(* or the promise covered with the others.                                 *)
(*                                                                         *)
(* Work that ended undone can be tried again, which plans it anew. Its     *)
(* card says once more what that starts, and the new try has that promise  *)
(* and no other: what they picked of the parts of the last one is over.    *)
(*                                                                         *)
(* Safety:                                                                 *)
(*  - no silent start: a part starts only under words the sovereign had    *)
(*    before them when they picked, and none by a pick from before they    *)
(*    last stopped everything (NoSilentStart; Charter Article 1)           *)
(*  - what the card said when they tried again holds, no more and no less  *)
(*    (TriedAsSaid)                                                        *)
(*  - in ask mode no card promises parts, and an earlier promise rests     *)
(*    (AskAsks)                                                            *)
(*  - another goal, or a part of a part, is always asked about             *)
(*    (OtherGoalAsks)                                                      *)
(* Liveness: every part that waits is on the card, sooner or later         *)
(* (NothingUnseen).                                                        *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Kids,      \* parts the crew may propose
          Same,      \* those of them that serve what the work serves, as its own parts
          MaxChanges,
          MaxTries  \* times the work may be tried again

Modes == {"ask", "pilot", "auto", "yolo"}

VARIABLES planner,  \* the work is a planner's: it proposes work and does none itself
          mode,
          changes,
          tries,    \* how often it was tried again
          work,     \* "offered" | "started" | "ended"
          said,     \* what its card says now, as drawn: it starts what it plans
          plans,    \* what it said when it was picked, as the ledger holds it
          parts,    \* [Kids -> "none" | "waits" | "started"]
          shown,    \* the parts the card names now, as drawn
          seen,     \* parts the sovereign had before them, by name, in a pick since they last
                    \* stopped everything
          named,    \* the parts a pick named, as the ledger holds them
          how       \* [Kids -> "none", or what started it: "plan" | "named" | "order"]

vars == <<planner, mode, changes, tries, work, said, plans, parts, shown, seen, named, how>>

Waiting == {k \in Kids : parts[k] = "waits"}

\* What the card of the offer, or of the work to be tried again, says in this mode.
Says == planner /\ mode \in {"pilot", "auto"}

Covered(k) == k \in named \/ (plans /\ k \in Same /\ mode # "ask")

\* What the card has to name: yolo starts them all by itself.
ToAsk == IF work = "started" /\ mode # "yolo" THEN {k \in Waiting : ~Covered(k)} ELSE {}

Init ==
    /\ planner \in BOOLEAN
    /\ mode \in Modes
    /\ changes = 0 /\ tries = 0
    /\ work = "offered"
    /\ said = Says
    /\ plans = FALSE
    /\ parts = [k \in Kids |-> "none"]
    /\ shown = {} /\ seen = {} /\ named = {}
    /\ how = [k \in Kids |-> "none"]

SetMode(m) ==
    /\ changes < MaxChanges /\ m # mode
    /\ mode' = m /\ changes' = changes + 1
    /\ UNCHANGED <<tries, planner, work, said, plans, parts, shown, seen, named, how>>

\* The screen is drawn again.
Draw ==
    /\ said' = Says /\ shown' = ToAsk
    /\ <<said', shown'>> # <<said, shown>>
    /\ UNCHANGED <<tries, planner, mode, changes, work, plans, parts, seen, named, how>>

\* "Start it": the ledger keeps what the card said, not what it would say now.
Start ==
    /\ work = "offered"
    /\ work' = "started" /\ plans' = said
    /\ UNCHANGED <<tries, planner, mode, changes, said, parts, shown, seen, named, how>>

\* Every part has gone its way, and the work ended undone.
End ==
    /\ work = "started" /\ Waiting = {}
    /\ work' = "ended"
    /\ UNCHANGED <<tries, planner, mode, changes, said, plans, parts, shown, seen, named, how>>

\* "Try again": a new try, with parts of its own.
Again ==
    /\ work = "ended" /\ tries < MaxTries
    /\ tries' = tries + 1
    /\ work' = "started" /\ plans' = said
    /\ parts' = [k \in Kids |-> "none"] /\ how' = [k \in Kids |-> "none"]
    /\ shown' = {} /\ seen' = {} /\ named' = {}
    /\ UNCHANGED <<planner, mode, changes, said>>

\* The standing order starts it. It says nothing of parts: it covers them itself while it stands.
StartByOrder ==
    /\ work = "offered" /\ mode = "yolo"
    /\ work' = "started"
    /\ UNCHANGED <<tries, planner, mode, changes, said, plans, parts, shown, seen, named, how>>

Propose(k) ==
    /\ work = "started" /\ parts[k] = "none"
    /\ parts' = [parts EXCEPT ![k] = "waits"]
    /\ UNCHANGED <<tries, planner, mode, changes, work, said, plans, shown, seen, named, how>>

\* "Start its N parts": those the card names that still wait.
StartParts ==
    /\ shown \cap Waiting # {} /\ ~(shown \subseteq named)
    /\ seen' = seen \cup shown
    /\ named' = named \cup (shown \cap Waiting)
    /\ UNCHANGED <<tries, planner, mode, changes, work, said, plans, parts, shown, how>>

\* `/stop all`. Yolo ends with it, or it would start them all again.
StopAll ==
    /\ changes < MaxChanges /\ changes' = changes + 1
    /\ mode' = IF mode = "yolo" THEN "pilot" ELSE mode
    /\ plans' = FALSE /\ named' = {} /\ seen' = {}
    /\ UNCHANGED <<tries, planner, work, said, parts, shown, how>>

\* Dispatch.tla TaskDecided, for a part whose turn it is.
Send(k) ==
    /\ k \in Waiting /\ (Covered(k) \/ mode = "yolo")
    /\ parts' = [parts EXCEPT ![k] = "started"]
    /\ how' = [how EXCEPT ![k] = IF k \in named THEN "named"
                                ELSE IF Covered(k) THEN "plan" ELSE "order"]
    /\ UNCHANGED <<tries, planner, mode, changes, work, said, plans, shown, seen, named>>

Next ==
    \/ \E m \in Modes : SetMode(m)
    \/ Draw \/ Start \/ StartByOrder \/ End \/ Again \/ StartParts \/ StopAll
    \/ \E k \in Kids : Propose(k) \/ Send(k)

Spec == Init /\ [][Next]_vars /\ WF_vars(Draw) /\ \A k \in Kids : WF_vars(Send(k))

---------------------------------------------------------------------------
TypeOK ==
    /\ planner \in BOOLEAN
    /\ mode \in Modes /\ changes \in 0..MaxChanges /\ tries \in 0..MaxTries
    /\ work \in {"offered", "started", "ended"} /\ {said, plans} \subseteq BOOLEAN
    /\ parts \in [Kids -> {"none", "waits", "started"}]
    /\ shown \subseteq Kids /\ seen \subseteq Kids /\ named \subseteq Kids
    /\ how \in [Kids -> {"none", "plan", "named", "order"}]

\* Only what was on the card when they picked is written down as picked, and starts.
NamedWereSeen == named \subseteq seen
NoSilentStart ==
    [][\A k \in Kids : how'[k] # how[k] =>
        /\ how'[k] = "named" => k \in seen
        /\ how'[k] = "plan" => plans]_vars

\* The words come from the card that was on the screen, and only a planner's has them.
WordsAsShown == [][plans' /\ (~plans \/ tries' # tries) => (Start \/ Again) /\ said]_vars
TriedAsSaid == [][tries' # tries => plans' = said]_vars
OnlyPlannersPromise == plans \/ said => planner

AskAsks ==
    [][mode = "ask" => \A k \in Kids : how'[k] \notin {how[k], "none"} => how'[k] = "named"]_vars

OtherGoalAsks == \A k \in Kids \ Same : how[k] # "plan"

Invariants == TypeOK /\ NamedWereSeen /\ OnlyPlannersPromise /\ OtherGoalAsks

\* Once a part is started it stays so, and only stopping everything takes a pick back.
PicksStand ==
    [][ tries' = tries =>
        /\ named \subseteq named' \/ StopAll
        /\ plans => plans' \/ StopAll
        /\ \A k \in Kids : how[k] # "none" => how'[k] = how[k] ]_vars

NothingUnseen == \A k \in Kids : k \in ToAsk ~> (k \in shown \/ k \notin ToAsk)
=============================================================================
