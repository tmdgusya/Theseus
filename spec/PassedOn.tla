------------------------------ MODULE PassedOn ------------------------------
(***************************************************************************)
(* What a talk settles, passed on to a crew at work (Words.tla,            *)
(* ConversationActs.tla).                                                  *)
(*                                                                         *)
(* While a crew works, the talk goes on, and may settle something that     *)
(* bears on the work. Theseus then offers to pass it on: what the          *)
(* sovereign said, in their words, and what Theseus adds, such as what the *)
(* two of them concluded. Once sent it is a word like any other, and       *)
(* Words.tla says how a crew hears it. This module specifies:              *)
(*  - nothing that Theseus wrote reaches a crew at work without a pick of  *)
(*    the sovereign, whatever the mode (Articles 1 and 8)                  *)
(*  - what is sent is what the card showed, once, and it leads back to     *)
(*    the pick, to the message that was being answered, and to those that  *)
(*    are quoted (Article 2). The pick and the word are one commit, so no  *)
(*    crash leaves a pick that reached nobody                              *)
(*  - the crew is told whose words are whose. What Theseus added is never  *)
(*    told as theirs, nor quoted as theirs later on, not even when it came *)
(*    too late for the crew and goes back to Theseus (Articles 1 and 5)    *)
(*  - every word that is sent tells its crew something new, and Theseus    *)
(*    does not offer again what was on its cards before, unless they ask   *)
(*    for it                                                               *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    Talks,       \* the sovereign may begin another talk, and go back to one
    Tasks,       \* work under way. A later try, or one that goes on after a limit, is a Task of its
                 \* own in the ledger and the same work here: what was on cards for the first counts
    Notes,       \* what Theseus may add, numbered from above the sentences of the sovereign
    MaxSaid,     \* messages the sovereign says in the talk; each has one sentence, its number
    MaxCards,
    MaxTyped     \* words they type to a crew themselves

ASSUME Notes \cap (0..MaxSaid + MaxTyped) = {}

None == 0

VARIABLES
    talk,      \* ledger: the messages of all talks: [of, theirs, notes, word]: its talk, whose text it
               \* holds, and the word that came back to Theseus in it, None for a message of theirs
    cards,     \* ledger: [task, theirs, notes, in, again]: what a card shows, the message it answers,
               \* and that they asked for it once more
    picks,     \* ledger: picks[c]: "none" | "sent" | "refused" | "declined"
    words,     \* ledger: [task, theirs, notes, card]: what was sent to a crew, None if they typed it
    state,     \* ledger: state[t]: "started" | "ended"
    heard,     \* ledger: heard[t]: what its crew was told: [word, theirs, notes]
    yolo       \* the mode; never a reason to send anything

vars == <<talk, cards, picks, words, state, heard, yolo>>

Range(s) == {s[i] : i \in DOMAIN s}
Said == {m \in DOMAIN talk : talk[m].word = None}
Typed == {w \in DOMAIN words : words[w].card = None}

\* The messages that are theirs alone. A word that was picked on a card and came back is not, for
\* Theseus wrote some of it
Own == {m \in DOMAIN talk : talk[m].word # None => words[talk[m].word].card = None}
\* What may be quoted as theirs in a talk
Quotable(c) == UNION {talk[m].theirs : m \in {n \in Own : talk[n].of = c}}

SameAs(a, b) == a.task = b.task /\ a.theirs = b.theirs /\ a.notes = b.notes
\* All that `new` holds is in some of `S`, each for the same work
Covered(new, S) ==
    LET same == {x \in S : x.task = new.task}
    IN  new.theirs \subseteq UNION {x.theirs : x \in same} /\ new.notes \subseteq UNION {x.notes : x \in same}
Sent == {w \in DOMAIN words : words[w].card # None}
\* Its crew was told all of this from the talk before, or will be in a moment
ToldAlready(c) == Covered(c, {words[w] : w \in Sent})
\* A later answer in the same talk offered something, so the cards before it are closed
Passed(i) == \E j \in DOMAIN cards :
    cards[j].in > cards[i].in /\ talk[cards[j].in].of = talk[cards[i].in].of

---------------------------------------------------------------------------
Init ==
    /\ talk = <<>> /\ cards = <<>> /\ words = <<>>
    /\ picks = [c \in 1..MaxCards |-> "none"]
    /\ state = [t \in Tasks |-> "started"] /\ heard = [t \in Tasks |-> <<>>]
    /\ yolo \in BOOLEAN

Say(c) ==
    /\ Cardinality(Said) < MaxSaid
    /\ talk' = Append(talk, [of |-> c, theirs |-> {Cardinality(Said) + 1}, notes |-> {}, word |-> None])
    /\ UNCHANGED <<cards, picks, words, state, heard, yolo>>

\* While it answers the newest message, Theseus offers to pass something on. What says nothing that
\* was not on its cards before is refused, unless they asked for it in a later message
Offer(t, theirs, notes, again) ==
    LET new == [task |-> t, theirs |-> theirs, notes |-> notes, in |-> Len(talk), again |-> again]
        before == {c \in DOMAIN cards : cards[c].in < Len(talk)}
    IN  /\ Len(cards) < MaxCards /\ talk # <<>>
        /\ theirs \cup notes # {} /\ theirs \subseteq Quotable(talk[Len(talk)].of)
        /\ state[t] = "started" /\ ~ToldAlready(new)
        /\ ~Covered(new, {cards[c] : c \in DOMAIN cards \ before})
        /\ Covered(new, Range(cards)) => again
        \* that they asked makes no difference to a card that says something new
        /\ cards' = Append(cards, [new EXCEPT !.again = again /\ Covered(new, Range(cards))])
        /\ UNCHANGED <<talk, picks, words, state, heard, yolo>>

\* The sovereign picks it: the pick and the word are one commit. It is refused, and that is on
\* record, when the work has ended since or its crew was told the same from another talk
Pick(c) ==
    /\ c \in DOMAIN cards /\ picks[c] = "none" /\ ~Passed(c)
    /\ LET card == cards[c]
           goes == state[card.task] = "started" /\ ~ToldAlready(card)
       IN  /\ picks' = [picks EXCEPT ![c] = IF goes THEN "sent" ELSE "refused"]
           /\ words' = IF ~goes THEN words
                       ELSE Append(words, [task |-> card.task, theirs |-> card.theirs,
                                           notes |-> card.notes, card |-> c])
    /\ UNCHANGED <<talk, cards, state, heard, yolo>>

Decline(c) ==
    /\ c \in DOMAIN cards /\ picks[c] = "none" /\ ~Passed(c)
    /\ picks' = [picks EXCEPT ![c] = "declined"]
    /\ UNCHANGED <<talk, cards, words, state, heard, yolo>>

\* They type something to the crew on the page of the work (Words.tla Say)
Type(t) ==
    /\ state[t] = "started" /\ Cardinality(Typed) < MaxTyped
    /\ words' = Append(words, [task |-> t, theirs |-> {MaxSaid + Cardinality(Typed) + 1},
                               notes |-> {}, card |-> None])
    /\ UNCHANGED <<talk, cards, picks, state, heard, yolo>>

Heard(t) == {h.word : h \in Range(heard[t])}
Waiting(t) == SelectSeq([w \in 1..Len(words) |-> w],
                        LAMBDA w : words[w].task = t /\ w \notin Heard(t))

\* The crew is told all that waits, between two steps: whose words are whose
Hear(t) ==
    /\ state[t] = "started" /\ Waiting(t) # <<>>
    /\ heard' = [heard EXCEPT ![t] = @ \o [i \in DOMAIN Waiting(t) |->
                    LET w == Waiting(t)[i]
                    IN  [word |-> w, theirs |-> words[w].theirs, notes |-> words[w].notes]]]
    /\ UNCHANGED <<talk, cards, picks, words, state, yolo>>

\* The work ends. What its crew did not hear comes back to Theseus in one of the talks, whose words
\* are whose
Settle(t, c) ==
    /\ state[t] = "started"
    /\ state' = [state EXCEPT ![t] = "ended"]
    /\ talk' = talk \o [i \in DOMAIN Waiting(t) |->
                    LET w == Waiting(t)[i]
                    IN  [of |-> c, theirs |-> words[w].theirs, notes |-> words[w].notes, word |-> w]]
    /\ UNCHANGED <<cards, picks, words, heard, yolo>>

SetMode == yolo' = ~yolo /\ UNCHANGED <<talk, cards, picks, words, state, heard>>

Next ==
    \/ SetMode \/ \E c \in Talks : Say(c) \/ \E t \in Tasks : Settle(t, c)
    \/ \E t \in Tasks : Type(t) \/ Hear(t)
    \/ \E t \in Tasks, theirs \in SUBSET (1..MaxSaid), notes \in SUBSET Notes, again \in BOOLEAN :
         Offer(t, theirs, notes, again)
    \/ \E c \in 1..MaxCards : Pick(c) \/ Decline(c)

Spec == Init /\ [][Next]_vars

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ Len(cards) <= MaxCards /\ Cardinality(Said) <= MaxSaid /\ yolo \in BOOLEAN
    /\ picks \in [1..MaxCards -> {"none", "sent", "refused", "declined"}]
    /\ state \in [Tasks -> {"started", "ended"}]

\* What a crew is sent from the talk, they picked: as the card showed it, to the work it named
OnlyByAPick ==
    \A w \in DOMAIN words : IF words[w].card = None THEN words[w].notes = {}
        ELSE /\ picks[words[w].card] = "sent"
             /\ SameAs(words[w], cards[words[w].card])

\* A pick that sent something sent one word
SentOnce ==
    \A c \in DOMAIN cards :
        Cardinality({w \in DOMAIN words : words[w].card = c}) = (IF picks[c] = "sent" THEN 1 ELSE 0)

\* A card leads to the message it answers, and what it quotes was said until then
Traced ==
    \A c \in DOMAIN cards :
        /\ cards[c].in \in DOMAIN talk
        /\ cards[c].theirs \subseteq
               UNION {talk[m].theirs : m \in {n \in Own : n <= cards[c].in /\ talk[n].of = talk[cards[c].in].of}}

\* The crew is told each word as it was sent, once
WhoseIsWhose ==
    \A t \in Tasks : \A i, j \in DOMAIN heard[t] :
        /\ heard[t][i].theirs = words[heard[t][i].word].theirs
        /\ heard[t][i].notes = words[heard[t][i].word].notes
        /\ i < j => heard[t][i].word < heard[t][j].word

\* Each word from a card tells something that no word from a card told before
NotToldTwice == \A w \in Sent : ~Covered(words[w], {words[v] : v \in {x \in Sent : x < w}})

NotOfferedTwice ==
    \A d \in DOMAIN cards :
        LET before == {c \in DOMAIN cards : c < d}
        IN  /\ Covered(cards[d], {cards[c] : c \in before}) => cards[d].again
            /\ ~Covered(cards[d], {cards[c] : c \in {x \in before : cards[x].in = cards[d].in}})

\* A word that comes back is told as it was sent, and nothing that Theseus wrote can be quoted as
\* the sovereign's from then on
BackAsItWas ==
    /\ \A m \in DOMAIN talk \ Said :
         /\ talk[m].theirs = words[talk[m].word].theirs /\ talk[m].notes = words[talk[m].word].notes
    /\ \A c \in Talks : Quotable(c) \cap Notes = {}

\* What a crew did not hear before its work ended, Theseus has
NobodyLeftWaiting ==
    \A w \in DOMAIN words : state[words[w].task] = "ended" =>
        w \in Heard(words[w].task) \/ \E m \in DOMAIN talk : talk[m].word = w

Invariants ==
    /\ TypeOK /\ OnlyByAPick /\ SentOnce /\ Traced /\ WhoseIsWhose /\ NotToldTwice
    /\ NotOfferedTwice /\ BackAsItWas /\ NobodyLeftWaiting

OnRecord ==
    [][/\ SubSeq(cards', 1, Len(cards)) = cards /\ SubSeq(words', 1, Len(words)) = words
       /\ SubSeq(talk', 1, Len(talk)) = talk]_vars

\* The mode sends nothing, and neither does an offer
OnlyThePick ==
    [][Len(words') > Len(words) /\ words'[Len(words')].card # None =>
        \E c \in 1..MaxCards : picks[c] = "none" /\ picks'[c] = "sent"]_vars

=============================================================================
