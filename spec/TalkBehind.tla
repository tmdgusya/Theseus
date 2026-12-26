----------------------------- MODULE TalkBehind -----------------------------
(***************************************************************************)
(* What a crew can read of the talk its work comes from (Briefing.tla,     *)
(* Conversation.tla).                                                      *)
(*                                                                         *)
(* A crew is told what the card of its work said. When that leaves open    *)
(* where the work should go, or what the sovereign likes, the crew may     *)
(* read the talk that led to the card. This module specifies:              *)
(*  - it reads the talk in which its work was offered: a part that of the  *)
(*    whole, a new try that of the first one. It reaches no other talk     *)
(*    (Article 2)                                                          *)
(*  - it reads pages, in the order things were said, and a page leaves     *)
(*    nothing out without saying how much there is before and after it     *)
(*    (Article 5)                                                          *)
(*  - what was said after the offer is marked as later                     *)
(*  - what a call gave is on record, so a script that runs again after a   *)
(*    crash is given the same, whatever was said meanwhile (Article 3)     *)
(*  - where there is no talk behind the work, the call says that           *)
(*  - the talk is background. Reading it changes nothing about what holds  *)
(*    for the work, which is what its card said (Article 1), and starts    *)
(*    and stops nothing                                                    *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    Talks,
    Tasks,       \* numbered in the order they are made; each has one run here
    MaxLines,    \* messages in all talks together, each with its answer
    MaxReads,    \* calls of one run
    Page,        \* messages on a page
    MaxCrashes

ASSUME Tasks \subseteq Nat \ {0} /\ Page > 0

None == 0

VARIABLES
    log,       \* ledger: log[m]: the talk that message m is in. Append-only
    state,     \* ledger: state[t]: "none" | "offered" | "started"
    from,      \* ledger: from[t]: the message whose answer offered t, None when none did
    part,      \* ledger: part[t]: the Task whose crew split t off
    tries,     \* ledger: tries[t]: the Task that t tries again
    brief,     \* ledger: brief[t]: the messages that the card of t quotes
    reads,     \* ledger: reads[t]: what the calls of its run gave, in their order
    given,     \* volatile: given[t]: what the script was given since it began, or began again
    holds,     \* what the crew of t holds to: the messages its orders are from
    crashes

vars == <<log, state, from, part, tries, brief, reads, given, holds, crashes>>
ledger == <<log, state, from, part, tries, brief>>

\* The Task that was offered or ordered itself, above a part and a new try
RECURSIVE Top(_)
Top(t) == IF tries[t] # None THEN Top(tries[t]) ELSE IF part[t] # None THEN Top(part[t]) ELSE t
Offered(t) == from[Top(t)]

\* The messages of the talk behind t
Behind(t) == IF Offered(t) = None THEN {} ELSE {m \in DOMAIN log : log[m] = log[Offered(t)]}

Min(a, b) == IF a < b THEN a ELSE b
Sorted(S) == SelectSeq([m \in 1..Len(log) |-> m], LAMBDA m : m \in S)
Last(s, n) == SubSeq(s, Len(s) - Min(n, Len(s)) + 1, Len(s))
First(s, n) == SubSeq(s, 1, Min(n, Len(s)))
Range(s) == {s[i] : i \in DOMAIN s}

\* A page of the talk behind t: the last messages before `at`, or the first ones after it. What it
\* does not have is counted
PageOf(t, way, at) ==
    LET talk == Behind(t)
        ms == IF way = "before" THEN Last(Sorted({m \in talk : m < at}), Page)
                                ELSE First(Sorted({m \in talk : m > at}), Page)
        least == IF ms = <<>> THEN at ELSE ms[1]
        most == IF ms = <<>> THEN at ELSE ms[Len(ms)]
        out == talk \ Range(ms)
    IN  [none |-> Offered(t) = None, way |-> way, at |-> at, upto |-> Len(log),
         lines |-> [i \in DOMAIN ms |-> [m |-> ms[i], later |-> ms[i] > Offered(t)]],
         earlier |-> Cardinality({m \in out : m < least \/ (way = "after" /\ m = at)}),
         further |-> Cardinality({m \in out : m > most \/ (way = "before" /\ m = at)})]

Unused(t) == state[t] = "none" /\ \A u \in Tasks : u < t => state[u] # "none"

---------------------------------------------------------------------------
Init ==
    /\ log = <<>> /\ crashes = 0
    /\ state = [t \in Tasks |-> "none"]
    /\ from = [t \in Tasks |-> None] /\ part = [t \in Tasks |-> None]
    /\ tries = [t \in Tasks |-> None] /\ brief = [t \in Tasks |-> {}]
    /\ reads = [t \in Tasks |-> <<>>] /\ given = [t \in Tasks |-> <<>>]
    /\ holds = [t \in Tasks |-> {}]

\* The sovereign says something in one of the talks, and is answered
Say(c) ==
    /\ Len(log) < MaxLines
    /\ log' = Append(log, c)
    /\ UNCHANGED <<state, from, part, tries, brief, reads, given, holds, crashes>>

\* The answer to the newest message of a talk offers work. Its card quotes that message, or nothing;
\* what may be quoted is Briefing.tla's
Offer(t, m, quoted) ==
    /\ Unused(t) /\ \A n \in DOMAIN log : log[n] = log[m] => n <= m
    /\ state' = [state EXCEPT ![t] = "offered"]
    /\ from' = [from EXCEPT ![t] = m]
    /\ brief' = [brief EXCEPT ![t] = quoted]
    /\ UNCHANGED <<log, part, tries, reads, given, holds, crashes>>

\* A crew sets out with what the card said
Sails(t, from_brief) == holds' = [holds EXCEPT ![t] = from_brief]
Start(t) ==
    /\ state[t] = "offered"
    /\ state' = [state EXCEPT ![t] = "started"]
    /\ Sails(t, brief[t])
    /\ UNCHANGED <<log, from, part, tries, brief, reads, given, crashes>>

\* Work that nobody offered: the sovereign typed it as a command, or ran it outside the bridge
Order(t) ==
    /\ Unused(t)
    /\ state' = [state EXCEPT ![t] = "started"]
    /\ UNCHANGED <<log, from, part, tries, brief, reads, given, holds, crashes>>

\* A crew splits off a part, or the sovereign has work tried again. Both have the brief of the first
Goes(t, u) ==
    /\ state[t] = "started" /\ Unused(u)
    /\ state' = [state EXCEPT ![u] = "started"]
    /\ Sails(u, brief[Top(t)])
    /\ UNCHANGED <<log, from, brief, reads, given, crashes>>
Split(t, u) == Goes(t, u) /\ part' = [part EXCEPT ![u] = t] /\ UNCHANGED tries
Again(t, u) ==
    /\ Goes(t, u) /\ \A v \in Tasks : tries[v] # t
    /\ tries' = [tries EXCEPT ![u] = t] /\ UNCHANGED part

\* The script of t calls thread.talk. A call that is on record gives what it gave
Next1(t) == Len(given[t]) + 1
Read(t, way, at) ==
    /\ state[t] = "started" /\ Next1(t) > Len(reads[t]) /\ Next1(t) <= MaxReads
    /\ LET page == PageOf(t, way, at) IN
       /\ reads' = [reads EXCEPT ![t] = Append(@, page)]
       /\ given' = [given EXCEPT ![t] = Append(@, page)]
    /\ UNCHANGED <<ledger, holds, crashes>>
Replay(t) ==
    /\ state[t] = "started" /\ Next1(t) <= Len(reads[t])
    /\ given' = [given EXCEPT ![t] = Append(@, reads[t][Next1(t)])]
    /\ UNCHANGED <<ledger, reads, holds, crashes>>

Crash ==
    /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1
    /\ given' = [t \in Tasks |-> <<>>]
    /\ UNCHANGED <<ledger, reads, holds>>

Next ==
    \/ \E c \in Talks : Say(c)
    \/ \E t \in Tasks, m \in DOMAIN log : \E quoted \in {{}, {m}} : Offer(t, m, quoted)
    \/ \E t \in Tasks : Start(t) \/ Order(t) \/ Replay(t)
    \/ \E t \in Tasks, way \in {"before", "after"}, at \in 0..MaxLines + 1 : Read(t, way, at)
    \/ \E t, u \in Tasks : Split(t, u) \/ Again(t, u)
    \/ Crash

Spec == Init /\ [][Next]_vars

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ Len(log) <= MaxLines /\ Range(log) \subseteq Talks /\ crashes \in 0..MaxCrashes
    /\ state \in [Tasks -> {"none", "offered", "started"}]
    /\ from \in [Tasks -> 0..MaxLines]
    /\ part \in [Tasks -> Tasks \cup {None}] /\ tries \in [Tasks -> Tasks \cup {None}]
    /\ \A t \in Tasks : Len(reads[t]) <= MaxReads

Pages(t) == Range(reads[t])
Ids(p) == {p.lines[i].m : i \in DOMAIN p.lines}

\* Nothing of another talk is ever read
OnlyItsTalk == \A t \in Tasks : \A p \in Pages(t) : Ids(p) \subseteq Behind(t)

InOrder ==
    \A t \in Tasks : \A p \in Pages(t) :
        \A i, j \in DOMAIN p.lines : i < j => p.lines[i].m < p.lines[j].m

\* Between the first and the last message of a page nothing of the talk is missing, nor between it
\* and the place it was asked for; it is full unless the talk ends there; and what is before and
\* after it is counted
NothingLeftOut ==
    \A t \in Tasks : \A p \in Pages(t) :
        LET then == {m \in Behind(t) : m <= p.upto}
            asked == {m \in then : IF p.way = "before" THEN m < p.at ELSE m > p.at}
        IN  /\ Cardinality(Ids(p)) = Min(Page, Cardinality(asked))
            /\ \A m \in asked \ Ids(p), n \in Ids(p) : IF p.way = "before" THEN m < n ELSE m > n
            /\ p.earlier + p.further + Len(p.lines) = Cardinality(then)
            /\ \A n \in Ids(p) : p.earlier = Cardinality({m \in then : m < n /\ m \notin Ids(p)})

LaterIsMarked ==
    \A t \in Tasks : \A p \in Pages(t) : \A i \in DOMAIN p.lines :
        p.lines[i].later <=> p.lines[i].m > Offered(t)

\* Work without a talk behind it is told so, and only such work
SaidWhereNoneIs == \A t \in Tasks : \A p \in Pages(t) : p.none <=> Offered(t) = None

\* What the crew holds to is what the card quoted, whatever it read
HoldsTheCard == \A t \in Tasks : state[t] = "started" => holds[t] = brief[Top(t)]

\* A script that runs again is given what is on record
SameAgain ==
    \A t \in Tasks :
        Len(given[t]) <= Len(reads[t]) /\ given[t] = SubSeq(reads[t], 1, Len(given[t]))

Invariants ==
    /\ TypeOK /\ OnlyItsTalk /\ InOrder /\ NothingLeftOut /\ LaterIsMarked /\ SaidWhereNoneIs
    /\ HoldsTheCard /\ SameAgain

\* To read is only that, and what was read stays on record
ReadsOnly == [][reads' # reads => UNCHANGED ledger]_vars
OnRecord ==
    [][\A t \in Tasks : /\ Len(reads'[t]) >= Len(reads[t])
                        /\ SubSeq(reads'[t], 1, Len(reads[t])) = reads[t]]_vars

=============================================================================
