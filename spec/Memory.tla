------------------------------- MODULE Memory -------------------------------
(***************************************************************************)
(* How Theseus finds what was said and decided before: the ledger is only  *)
(* read, an index over it can be thrown away and made again, and a search  *)
(* says what it knows and where that stands.                               *)
(*                                                                         *)
(*  - The source is the ledger: messages, final answers, offers, what the  *)
(*    sovereign picked, reports, and also scripts, files and output that   *)
(*    must not be found. It is one line of commits, whoever writes (SQLite *)
(*    lets one process write at a time)                                    *)
(*  - The index is a file of its own. A process holds that file's lock     *)
(*    while it adds to it, and what it adds and how far it got are one     *)
(*    commit. It may cover any part of the source, not only a beginning:   *)
(*    each table has a cursor of its own                                   *)
(*  - A search reads the index first and the source after it, in two       *)
(*    steps, as no snapshot spans two files. Text and whether an offer was *)
(*    picked are taken from the source, never from the index               *)
(*  - "There is no record" is said only when the index covered all there   *)
(*    was. Otherwise the answer is "not known"                             *)
(*                                                                         *)
(* Charter Articles 1 (what is a decision), 2 (back to the source), 3 (the *)
(* source is never rewritten), 4 (nothing enters the World by itself) and  *)
(* 5 (what is not known is said). TLC checks this in a small world         *)
(* (Memory.cfg, and MemoryProgress.tla for what must happen some day).     *)
(* MemoryProof.tla proves the safety properties for any size.              *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS
    Plain,       \* kinds of text that may be found: "said", "reply", "report"
    Hidden,      \* kinds that must not: "script", "file", "output"
    Convs,       \* conversations of one project
    Words,       \* what a text says and a search looks for
    Procs,       \* processes that share the ledger
    Talkers,     \* those in which Theseus answers the sovereign. Only they search
    Around,      \* how many records before and after one are read with it
    \* Bounds for TLC. No proof uses them
    MaxRecords, MaxCrashes, MaxBreaks

\* For TLC: conversations and words can change places, and nothing else changes
Alike == Permutations(Convs) \cup Permutations(Words)

Cards == {"offer", "pick", "order"}
Kinds == Plain \cup Hidden \cup Cards
Indexed == Plain \cup Cards             \* a list of what goes in: a new kind stays out

ASSUME KindsApart == Plain \cap Hidden = {} /\ Cards \cap (Plain \cup Hidden) = {}
ASSUME TalkersAreProcs == Talkers \subseteq Procs
ASSUME AroundIsNat == Around \in Nat

VARIABLES
    source,      \* ledger: all that was recorded, in the order of the commits
    world,       \* the World: the picks that were written into it
    from,        \* from[c]: where what is still sent of conversation c begins
    index,       \* [ok, gen, entries, done]: usable or not, which file, what is in it, what it covers
    work,        \* volatile: work[p]: the file p has locked, and how much of the source it sees
    find,        \* volatile: find[p]: the search p is at, and what came of it
    crashes, breaks

vars == <<source, world, from, index, work, find, crashes, breaks>>
memory == <<index, work, find>>

Record == [kind : Kinds, conv : Convs, word : Words, of : Nat]

---------------------------------------------------------------------------
\* What the source says. n: only the first n records count

PickedBy(s, n, i) == \E j \in 1..n : s[j].kind = "pick" /\ s[j].of = i
OrderedBy(s, n, i) == \E j \in 1..n : s[j].kind = "order" /\ s[j].of = i
ReplacedBy(s, n, i) == \E j \in 1..n : s[j].kind = "offer" /\ s[j].of = i

\* What became of an offer. Work that a standing order started was picked by nobody
State(s, n, i) ==
    IF s[i].kind # "offer" THEN "no offer"
    ELSE IF PickedBy(s, n, i) THEN "picked"
    ELSE IF OrderedBy(s, n, i) THEN "ordered"
    ELSE IF ReplacedBy(s, n, i) THEN "replaced"
    ELSE "open"

IsOpen(i) == i \in 1..Len(source) /\ State(source, Len(source), i) = "open"
Matches(i, w) == source[i].kind \in Indexed /\ source[i].word = w

\* What the index keeps of record i, and nothing about what became of it: that may change
Entry(s, i) == [src |-> i, kind |-> s[i].kind, conv |-> s[i].conv, word |-> s[i].word]
Build(s, D) == {Entry(s, i) : i \in {j \in D : s[j].kind \in Indexed}}

\* What a search gives back: the record itself, where it stands, and what is known about it by now
Result(s, n, i) == [src |-> i, rec |-> s[i], state |-> State(s, n, i), asOf |-> n]

Empty == [ok |-> TRUE, entries |-> {}, done |-> {}]
Idle == [on |-> FALSE, gen |-> 0, upto |-> 0]
Quiet == [pc |-> "idle", conv |-> "none", word |-> "none",
          asked |-> 0, kept |-> 1, recent |-> {},
          ok |-> FALSE, cand |-> {}, cov |-> {}, more |-> FALSE,
          got |-> {}, says |-> "nothing", full |-> FALSE, asOf |-> 0]

\* What of conversation c is sent with every message, found or not
Recent(s, k, c) == {i \in k..Len(s) : s[i].conv = c /\ s[i].kind \in Indexed}

Init ==
    /\ source = <<>> /\ world = {}
    /\ from = [c \in Convs |-> 1]
    /\ index = [ok |-> FALSE, gen |-> 0, entries |-> {}, done |-> {}]
    /\ work = [p \in Procs |-> Idle]
    /\ find = [p \in Procs |-> Quiet]
    /\ crashes = 0 /\ breaks = 0

---------------------------------------------------------------------------
\* Outside memory: the rest of Theseus writes the ledger and the World as it did before

Commit1(r) ==
    /\ Len(source) < MaxRecords
    /\ source' = Append(source, r)
    /\ UNCHANGED <<world, from, index, work, find, crashes, breaks>>

Write(k, c, w) == Commit1([kind |-> k, conv |-> c, word |-> w, of |-> 0])

\* Theseus offers something, in place of an older offer or not (0)
Offer(c, w, old) ==
    /\ old # 0 => IsOpen(old) /\ source[old].conv = c
    /\ Commit1([kind |-> "offer", conv |-> c, word |-> w, of |-> old])

\* The sovereign picks an offer
Pick(o) ==
    /\ IsOpen(o)
    /\ Commit1([kind |-> "pick", conv |-> source[o].conv, word |-> source[o].word, of |-> o])

\* A standing order starts it (yolo): nobody picked this one
Order(o) ==
    /\ IsOpen(o)
    /\ Commit1([kind |-> "order", conv |-> source[o].conv, word |-> source[o].word, of |-> o])

\* What was picked is written into the World
Inscribe(i) ==
    /\ i \in 1..Len(source) /\ source[i].kind = "pick" /\ i \notin world
    /\ world' = world \cup {i}
    /\ UNCHANGED <<source, from, index, work, find, crashes, breaks>>

\* The oldest message of a conversation is not sent any more. The source keeps it
Drop(c, i) ==
    /\ i \in from[c]..Len(source) /\ source[i].conv = c
    /\ \A j \in from[c]..(i - 1) : source[j].conv # c
    /\ from' = [from EXCEPT ![c] = i + 1]
    /\ UNCHANGED <<source, world, index, work, find, crashes, breaks>>

Outside ==
    \/ \E k \in Plain \cup Hidden, c \in Convs, w \in Words : Write(k, c, w)
    \/ \E c \in Convs, w \in Words, old \in 0..Len(source) : Offer(c, w, old)
    \/ \E o \in 1..Len(source) : Pick(o) \/ Order(o)
    \/ \E i \in 1..Len(source) : Inscribe(i)
    \/ \E c \in Convs, i \in 1..Len(source) : Drop(c, i)

---------------------------------------------------------------------------
\* The index

CaughtUp == index.ok /\ 1..Len(source) \subseteq index.done
Locked == \E q \in Procs : work[q].on /\ work[q].gen = index.gen

\* p takes the lock of the file and sees the source as it is now. Where the file is missing or
\* broken, p makes a new one
IndexBegin(p) ==
    /\ ~work[p].on /\ ~Locked /\ ~CaughtUp
    /\ work' = [work EXCEPT ![p] = [on |-> TRUE, gen |-> index.gen, upto |-> Len(source)]]
    /\ index' = IF index.ok THEN index
                ELSE [ok |-> TRUE, gen |-> index.gen, entries |-> {}, done |-> {}]
    /\ UNCHANGED <<source, world, from, find, crashes, breaks>>

\* p adds what it read of D, and that it did, in one commit. When the file was deleted meanwhile, p
\* wrote into one that nobody opens any more
IndexCommit(p, D) ==
    /\ work[p].on
    /\ IF work[p].gen = index.gen
       THEN /\ D \subseteq (1..work[p].upto) \ index.done
            /\ D = {} => 1..work[p].upto \subseteq index.done    \* nothing left to add
            /\ index' = [index EXCEPT !.entries = @ \cup Build(source, D), !.done = @ \cup D]
       ELSE D = {} /\ UNCHANGED index
    /\ work' = [work EXCEPT ![p] = Idle]
    /\ UNCHANGED <<source, world, from, find, crashes, breaks>>

\* The file is deleted, or found to be broken. Whoever had it open has the old one
IndexLost ==
    /\ index.ok /\ breaks < MaxBreaks
    /\ index' = [ok |-> FALSE, gen |-> index.gen + 1, entries |-> {}, done |-> {}]
    /\ breaks' = breaks + 1
    /\ UNCHANGED <<source, world, from, work, find, crashes>>

---------------------------------------------------------------------------
\* Search and read

\* Theseus looks for w while it answers in conversation c
Ask(p, c, w) ==
    /\ p \in Talkers /\ find[p].pc \in {"idle", "answered"}
    /\ find' = [find EXCEPT ![p] =
           [Quiet EXCEPT !.pc = "asked", !.conv = c, !.word = w, !.asked = Len(source),
                         !.kept = from[c], !.recent = Recent(source, from[c], c)]]
    /\ UNCHANGED <<source, world, from, index, work, crashes, breaks>>

Hits(w) == {e.src : e \in {x \in index.entries : x.word = w}}

\* First the index: some of what it has, at least one if it has any
Look(p, H) ==
    /\ find[p].pc = "asked" /\ index.ok
    /\ H \subseteq Hits(find[p].word) /\ (H = {} => Hits(find[p].word) = {})
    /\ find' = [find EXCEPT ![p].pc = "looked", ![p].ok = TRUE, ![p].cand = H,
                    ![p].cov = index.done, ![p].more = (H # Hits(find[p].word))]
    /\ UNCHANGED <<source, world, from, index, work, crashes, breaks>>

\* The index is missing or broken, or whoever writes it takes too long. The search goes on without
LookFails(p) ==
    /\ find[p].pc = "asked"
    /\ find' = [find EXCEPT ![p].pc = "looked", ![p].ok = FALSE]
    /\ UNCHANGED <<source, world, from, index, work, crashes, breaks>>

\* Then the source, which has all the index had, and maybe more
Covers(D, n) == \A i \in 1..n : source[i].kind \in Indexed => i \in D

Resolve(p) ==
    /\ find[p].pc = "looked"
    /\ LET n == Len(source)
           f == find[p]
           full == f.ok /\ Covers(f.cov, n)
       IN find' = [find EXCEPT ![p].pc = "answered", ![p].asOf = n, ![p].full = full,
                       ![p].got = {Result(source, n, i) : i \in f.cand},
                       ![p].says = IF f.cand # {} THEN "found" ELSE IF full THEN "none" ELSE "unknown",
                       ![p].cand = {}, ![p].cov = {}]
    /\ UNCHANGED <<source, world, from, index, work, crashes, breaks>>

\* What stands around record i in its conversation, from the source. What must not be found is left
\* out here too, and asking for it by name is refused
Near(i) == {j \in 1..Len(source) : /\ j <= i + Around /\ i <= j + Around
                                   /\ source[j].conv = source[i].conv
                                   /\ source[j].kind \in Indexed}
Read(p, i) ==
    /\ find[p].pc = "answered"
    /\ i \in 1..Len(source) /\ source[i].kind \in Indexed
    /\ find' = [find EXCEPT ![p].got = @ \cup {Result(source, Len(source), j) : j \in Near(i)}]
    /\ UNCHANGED <<source, world, from, index, work, crashes, breaks>>

\* p dies. Its lock goes with it and what it had not committed is gone. An answer is taken up again
Crash(p) ==
    /\ crashes < MaxCrashes /\ (work[p].on \/ find[p].pc # "idle")
    /\ crashes' = crashes + 1
    /\ work' = [work EXCEPT ![p] = Idle]
    /\ find' = [find EXCEPT ![p] = IF @.pc = "idle" THEN @ ELSE
           [@ EXCEPT !.pc = "asked", !.ok = FALSE, !.cand = {}, !.cov = {}, !.more = FALSE,
                     !.got = {}, !.says = "nothing", !.full = FALSE, !.asOf = 0]]
    /\ UNCHANGED <<source, world, from, index, breaks>>

MemoryStep ==
    \/ IndexLost
    \/ \E p \in Procs :
        \/ IndexBegin(p)
        \/ \E D \in SUBSET (1..work[p].upto) : IndexCommit(p, D)
        \/ \E c \in Convs, w \in Words : Ask(p, c, w)
        \/ \E H \in SUBSET Hits(find[p].word) : Look(p, H)
        \/ LookFails(p)
        \/ Resolve(p)
        \/ \E i \in 1..Len(source) : Read(p, i)
        \/ Crash(p)

Next == Outside \/ MemoryStep
Spec == Init /\ [][Next]_vars

---------------------------------------------------------------------------
\* Safety

\* The index says nothing that the source does not, and only of what it says it covers (Article 2)
IndexFromSource ==
    /\ index.done \subseteq 1..Len(source)
    /\ \A e \in index.entries : e.src \in index.done /\ e = Entry(source, e.src)

\* All that is covered is there: what is in the file follows from the source alone. So an index made
\* again from the same source is the same, whoever made it, in whatever steps
SameWhenRebuilt ==
    /\ index.entries = Build(source, index.done)
    /\ CaughtUp => index.entries = Build(source, 1..Len(source))

\* Scripts, files and output are neither in the index nor in a result
HiddenStaysOut ==
    /\ \A e \in index.entries : source[e.src].kind \notin Hidden /\ e.kind \notin Hidden
    /\ \A p \in Procs : \A r \in find[p].got : r.rec.kind \notin Hidden

\* Each result leads to the record it is from, and says what stands there (Article 2)
ResultsAreTraced ==
    \A p \in Procs : \A r \in find[p].got :
        r.src \in 1..Len(source) /\ r.rec = source[r.src]

\* What is shown as picked was picked by the sovereign (Article 1)
OnlyPicksAreDecisions ==
    \A p \in Procs : \A r \in find[p].got :
        r.state = "picked" => PickedBy(source, Len(source), r.src)

\* What is said of an offer was so when the source was read, however old the index: one that was
\* picked is not told as open, nor one that was replaced
StatesAreTrue ==
    \A p \in Procs : \A r \in find[p].got :
        r.asOf \in find[p].asked..Len(source) /\ r.state = State(source, r.asOf, r.src)

\* "There is no record" is true of all there was when it was asked, at least (Article 5)
NoneMeansNone ==
    \A p \in Procs : find[p].says = "none" =>
        /\ find[p].asOf \in find[p].asked..Len(source)
        /\ \A i \in 1..find[p].asOf : ~Matches(i, find[p].word)

\* A search that says it saw everything gave back everything, from every conversation, also what was
\* dropped from this one
FullMeansAll ==
    \A p \in Procs : find[p].pc = "answered" /\ find[p].full /\ ~find[p].more =>
        \A i \in 1..find[p].asOf : Matches(i, find[p].word) => \E r \in find[p].got : r.src = i

\* What is still sent of the talk goes along whatever is found: only what was dropped is missing
RecentGoesAlong ==
    \A p \in Procs : find[p].pc # "idle" =>
        \A i \in 1..find[p].asked :
            source[i].conv = find[p].conv /\ source[i].kind \in Indexed /\ i >= find[p].kept
                => i \in find[p].recent

\* Only Theseus who talks with the sovereign searches
OnlyTalkersSearch == \A p \in Procs \ Talkers : find[p] = Quiet

\* What is in the World was picked (Article 4)
WorldIsPicked == \A i \in world : i \in 1..Len(source) /\ source[i].kind = "pick"

\* One process at a time writes the file that is in use
OneWriter == \A p, q \in Procs :
    work[p].on /\ work[q].on /\ work[p].gen = index.gen /\ work[q].gen = index.gen => p = q

Safety ==
    /\ IndexFromSource /\ SameWhenRebuilt /\ HiddenStaysOut /\ ResultsAreTraced
    /\ OnlyPicksAreDecisions /\ StatesAreTrue /\ NoneMeansNone /\ FullMeansAll
    /\ RecentGoesAlong /\ OnlyTalkersSearch /\ WorldIsPicked /\ OneWriter

\* Memory writes neither the ledger nor the World: whoever changes them leaves memory as it is, and
\* the other way round (Articles 3 and 4)
MemoryOnlyReads == [][UNCHANGED <<source, world>> \/ UNCHANGED memory]_vars

\* The source only grows (Article 3)
SourceStays == [][/\ Len(source) <= Len(source')
                  /\ \A i \in 1..Len(source) : source'[i] = source[i]]_vars

\* A broken, missing or locked index never keeps an answer waiting
NeverInTheWay ==
    /\ \A p \in Procs : find[p].pc = "asked" => ENABLED LookFails(p)
    /\ \A p \in Procs : find[p].pc = "looked" => ENABLED Resolve(p)
=============================================================================
