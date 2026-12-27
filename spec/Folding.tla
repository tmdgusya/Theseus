------------------------------ MODULE Folding ------------------------------
(***************************************************************************)
(* What of a long transcript is sent to the model, and how the rest is     *)
(* opened again (docs/compaction-design.md). It refines what AgentLoop.tla *)
(* leaves open: there a request carries the transcript.                    *)
(*                                                                         *)
(*  - the transcript is only added to. What is sent is worked out from it  *)
(*    and the room of the model, so whoever goes on after a crash sends    *)
(*    the same (Article 3)                                                 *)
(*  - once more than Most of the room is filled, it is brought down to     *)
(*    half: results of old steps are folded, then the oldest steps are     *)
(*    left out, and only then are results of the newest Keep steps folded, *)
(*    and steps left out down to the last one                              *)
(*  - a fold names the record of its own result, and so does a line of the *)
(*    note that stands for the steps left out. The note counts those it    *)
(*    has no line for (Articles 2, 5)                                      *)
(*  - what somebody said is always sent, and the newest step is whole      *)
(*  - a record opens for the Task it belongs to, as it was written         *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    Rooms,       \* what the models that may be used can take
    BigSize,     \* a long result. A short one, a call, a word, a fold and a note take 1
    Keep,        \* the newest steps whose results are folded last
    Lines,       \* lines the note has room for
    MaxSteps, MaxSaid, MaxCrashes, MaxSwitches

ASSUME Keep > 0 /\ Lines > 0 /\ \A r \in Rooms : r >= 8

Mine == "mine"
Other == "other"
None == 0

VARIABLES
    records,     \* ledger: [task, done, text]. An earlier run of this Task and another Task have one
    transcript,  \* ledger: of one run: what was said, calls and their results. Append-only
    room,        \* of the model in use
    marks,       \* volatile: which steps are folded, and how many of the oldest are left out
    sent,        \* the last request: what it held, and how much of the transcript there was
    crashes, switches

vars == <<records, transcript, room, marks, sent, crashes, switches>>

Said == [k |-> "said", step |-> 0, rec |-> None, big |-> FALSE, text |-> None, of |-> None]
CallOf(n, r) == [k |-> "call", step |-> n, rec |-> r, big |-> FALSE, text |-> None, of |-> None]
\* `of`: the record that the step opened, None when it did something else
ResultOf(n, r, big, text, of) ==
    [k |-> "result", step |-> n, rec |-> r, big |-> big, text |-> text, of |-> of]

Most(r) == r - 1
Half(r) == r \div 2
Fresh == [folded |-> {}, gone |-> 0]

Steps(tr) == Cardinality({i \in DOMAIN tr : tr[i].k = "call"})
Open == transcript # <<>> /\ transcript[Len(transcript)].k = "call"   \* a script is running

RECURSIVE Sum(_, _)
Sum(tr, m) ==
    IF tr = <<>> THEN 0 ELSE
    LET e == Head(tr) IN
    Sum(Tail(tr), m) +
        (IF e.k # "said" /\ e.step <= m.gone THEN 0
         ELSE IF e.big /\ e.step \notin m.folded THEN BigSize ELSE 1)

\* Results of steps up to `last` that can still be folded
Foldable(tr, m, last) ==
    {tr[i].step : i \in {j \in DOMAIN tr :
        tr[j].big /\ tr[j].step \notin m.folded /\ tr[j].step > m.gone /\ tr[j].step <= last}}
Oldest(S) == CHOOSE n \in S : \A o \in S : n <= o

RECURSIVE Fold(_, _, _, _)
Fold(tr, m, r, last) ==
    LET can == Foldable(tr, m, last) IN
    IF Sum(tr, m) <= Half(r) \/ can = {} THEN m
    ELSE Fold(tr, [m EXCEPT !.folded = @ \cup {Oldest(can)}], r, last)

RECURSIVE Drop(_, _, _, _)
Drop(tr, m, r, least) ==
    IF Sum(tr, m) <= Half(r) \/ Steps(tr) <= m.gone + least THEN m
    ELSE Drop(tr, [m EXCEPT !.gone = @ + 1], r, least)

Before(n, k) == IF n > k THEN n - k ELSE 0

\* Right before a request
Settle(tr, m, r) ==
    IF Sum(tr, m) <= Most(r) THEN m ELSE
    LET n == Steps(tr)
        a == Fold(tr, m, r, Before(n, Keep))
        b == Drop(tr, a, r, Keep)
        c == Fold(tr, b, r, Before(n, 1))
    IN  Drop(tr, c, r, 1)

\* The same from the transcript alone: a request went out before each call
RECURSIVE Replay(_, _, _, _)
Replay(tr, i, m, r) ==
    IF i > Len(tr) THEN m
    ELSE Replay(tr, i + 1, IF tr[i].k = "call" THEN Settle(SubSeq(tr, 1, i - 1), m, r) ELSE m, r)

---------------------------------------------------------------------------
(* The request *)

Item(e, m) ==
    [k |-> e.k, step |-> e.step, rec |-> e.rec, text |-> e.text,
     how |-> IF e.k = "result" /\ e.big /\ e.step \in m.folded THEN "fold" ELSE "whole",
     lines |-> {}, more |-> 0]

RecOf(tr, n) == LET i == CHOOSE j \in DOMAIN tr : tr[j].k = "call" /\ tr[j].step = n IN tr[i].rec

\* The newest of the steps left out have a line, with the record of each
Note(tr, m) ==
    LET told == {n \in 1..m.gone : n + Lines > m.gone} IN
    [k |-> "note", step |-> 0, rec |-> None, text |-> None, how |-> "whole",
     lines |-> {[step |-> n, rec |-> RecOf(tr, n)] : n \in told},
     more |-> m.gone - Cardinality(told)]

RECURSIVE Items(_, _)
Items(tr, m) ==
    IF tr = <<>> THEN <<>> ELSE
    LET e == Head(tr) IN
    (IF e.k # "said" /\ e.step <= m.gone THEN <<>> ELSE <<Item(e, m)>>) \o Items(Tail(tr), m)

\* What was said while the steps left out went on comes before the note
Show(tr, m) ==
    IF m.gone = 0 THEN Items(tr, m) ELSE
    LET until == CHOOSE i \in DOMAIN tr : tr[i].k = "result" /\ tr[i].step = m.gone IN
    Items(SubSeq(tr, 1, until), m) \o <<Note(tr, m)>> \o Items(SubSeq(tr, until + 1, Len(tr)), m)

---------------------------------------------------------------------------
Init ==
    /\ records = <<[task |-> Mine, done |-> TRUE, text |-> 1],
                   [task |-> Other, done |-> TRUE, text |-> 2]>>
    /\ transcript = <<Said>>          \* the briefing
    /\ room \in Rooms /\ marks = Fresh
    /\ sent = [items |-> <<>>, upto |-> 0, room |-> None]
    /\ crashes = 0 /\ switches = 0

Say ==
    /\ ~Open /\ Cardinality({i \in DOMAIN transcript : transcript[i].k = "said"}) < MaxSaid
    /\ transcript' = Append(transcript, Said)
    /\ UNCHANGED <<records, room, marks, sent, crashes, switches>>

\* A request goes out, and the model answers with a script
Request ==
    /\ ~Open /\ Steps(transcript) < MaxSteps
    /\ LET m == Settle(transcript, marks, room)
           r == Len(records) + 1 IN
       /\ marks' = m
       /\ sent' = [items |-> Show(transcript, m), upto |-> Len(transcript), room |-> room]
       /\ transcript' = Append(transcript, CallOf(Steps(transcript) + 1, r))
       /\ records' = Append(records, [task |-> Mine, done |-> FALSE, text |-> None])
    /\ UNCHANGED <<room, crashes, switches>>

\* The script ends. Its result is in the record and in the transcript in one commit
Ends(big, text, of) ==
    LET call == transcript[Len(transcript)] IN
    /\ records' = [records EXCEPT ![call.rec] = [@ EXCEPT !.done = TRUE, !.text = text]]
    /\ transcript' = Append(transcript, ResultOf(call.step, call.rec, big, text, of))
    /\ UNCHANGED <<room, marks, sent, crashes, switches>>

Works == Open /\ \E big \in BOOLEAN : Ends(big, transcript[Len(transcript)].rec, None)

MayOpen(r) == records[r].task = Mine /\ records[r].done
\* exec.read: any number may be asked for
Reads ==
    /\ Open
    /\ \E r \in DOMAIN records :
        IF MayOpen(r) THEN Ends(TRUE, records[r].text, r)
        ELSE Ends(FALSE, transcript[Len(transcript)].rec, None)   \* it says that it was refused

\* The process dies. Whoever goes on has the ledger
Crash ==
    /\ crashes < MaxCrashes /\ crashes' = crashes + 1
    /\ marks' = Replay(transcript, 1, Fresh, room)
    /\ UNCHANGED <<records, transcript, room, sent, switches>>

\* Another model takes over, or the provider said that it was still too long
Switch ==
    /\ switches < MaxSwitches /\ switches' = switches + 1
    /\ \E r \in Rooms \ {room} :
        room' = r /\ marks' = Replay(transcript, 1, Fresh, r)
    /\ UNCHANGED <<records, transcript, sent, crashes>>

Next == Say \/ Request \/ Works \/ Reads \/ Crash \/ Switch
Spec == Init /\ [][Next]_vars

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ room \in Rooms /\ marks.gone \in 0..MaxSteps /\ marks.folded \subseteq 1..MaxSteps
    /\ Steps(transcript) <= MaxSteps

Then == SubSeq(transcript, 1, sent.upto)
Sent == DOMAIN sent.items
At(i) == sent.items[i]

\* All that was said is sent
WordsStay ==
    Cardinality({i \in Sent : At(i).k = "said"}) = Cardinality({i \in DOMAIN Then : Then[i].k = "said"})

\* The newest step is there, and its result whole
NewestStays ==
    Steps(Then) > 0 =>
        \E i \in Sent : At(i).k = "result" /\ At(i).step = Steps(Then) /\ At(i).how = "whole"

\* No call without its result right after it, and no result without its call
PairedAlways ==
    \A i \in Sent :
        /\ At(i).k = "call" => i + 1 \in Sent /\ At(i + 1).k = "result" /\ At(i + 1).step = At(i).step
        /\ At(i).k = "result" => i > 1 /\ At(i - 1).k = "call" /\ At(i - 1).step = At(i).step

\* What is folded or left out can be opened, and holds what the model saw
Opens(rec, step) ==
    /\ rec \in DOMAIN records /\ MayOpen(rec)
    /\ \E i \in DOMAIN Then :
        Then[i].k = "result" /\ Then[i].step = step /\ Then[i].rec = rec /\ Then[i].text = records[rec].text
FoldsOpen ==
    \A i \in Sent :
        /\ At(i).how = "fold" => Opens(At(i).rec, At(i).step)
        /\ \A l \in At(i).lines : Opens(l.rec, l.step)

\* Every step is sent, has a line or is counted
NothingHidden ==
    LET shown == Cardinality({i \in Sent : At(i).k = "call"})
        notes == {i \in Sent : At(i).k = "note"}
    IN  /\ Cardinality(notes) <= 1
        /\ Steps(Then) = shown +
            (IF notes = {} THEN 0
             ELSE LET n == At(CHOOSE i \in notes : TRUE) IN Cardinality(n.lines) + n.more)

\* It fits, unless there is nothing left to leave out
Size(it) == IF it.k = "result" /\ it.how = "whole"
                 /\ \E i \in DOMAIN Then : Then[i].k = "result" /\ Then[i].step = it.step /\ Then[i].big
            THEN BigSize ELSE 1
RECURSIVE Weigh(_)
Weigh(s) == IF s = <<>> THEN 0 ELSE Size(Head(s)) + Weigh(Tail(s))
ItFits ==
    sent.room # None =>
        Weigh(sent.items) <= sent.room \/ Cardinality({i \in Sent : At(i).k = "call"}) <= 1

OwnRecordsOnly ==
    \A i \in DOMAIN transcript :
        transcript[i].of # None => records[transcript[i].of].task = Mine
OpensTheSame ==
    \A i \in DOMAIN transcript :
        transcript[i].of # None =>
            transcript[i].text # None /\ transcript[i].text = records[transcript[i].of].text

\* Whoever goes on from the transcript alone sends the same
SameWhenResumed == marks = Replay(transcript, 1, Fresh, room)

Invariants ==
    /\ TypeOK /\ WordsStay /\ NewestStays /\ PairedAlways /\ FoldsOpen /\ NothingHidden /\ ItFits
    /\ OwnRecordsOnly /\ OpensTheSame /\ SameWhenResumed

TranscriptStays ==
    [][/\ Len(transcript') >= Len(transcript)
       /\ SubSeq(transcript', 1, Len(transcript)) = transcript]_vars
RecordsStay == [][\A r \in DOMAIN records : records[r].done => records'[r] = records[r]]_vars

Requests == sent' # sent /\ room' = room
\* A step is left out only when no older result than the newest Keep could be folded instead, and
\* one of those Keep only when none but the last could. Those left out count too: they were folded
\* first
FoldBeforeDrop ==
    [][Requests /\ marks'.gone > marks.gone =>
        LET n == Steps(transcript)
            all == [marks' EXCEPT !.gone = marks.gone] IN
        /\ Foldable(transcript, all, Before(n, Keep)) = {}
        /\ marks'.gone > Before(n, Keep) => Foldable(transcript, all, Before(n, 1)) = {}]_vars

\* Results of the newest Keep steps are folded only when leaving out all before them was not enough
NewestFoldedLast ==
    [][Requests =>
        LET n == Steps(transcript) IN
        (\E s \in marks'.folded \ marks.folded : s > Before(n, Keep)) => marks'.gone >= Before(n, Keep)]_vars

\* Between two times it is brought down, a request begins with all of the last one
StartStays ==
    [][Requests /\ sent.room = room /\ marks' = marks =>
        /\ Len(sent'.items) >= Len(sent.items)
        /\ SubSeq(sent'.items, 1, Len(sent.items)) = sent.items]_vars
\* and that happens only when Most of the room is filled
OnlyWhenFull == [][Requests /\ marks' # marks => Sum(transcript, marks) > Most(room)]_vars

=============================================================================
