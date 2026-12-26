------------------------------- MODULE Words -------------------------------
(***************************************************************************)
(* What the sovereign says to a crew at work (Briefing.tla, AgentLoop.tla, *)
(* Dispatch.tla).                                                          *)
(*                                                                         *)
(* They open a piece of work, watch it, and say something to it, or pick a *)
(* card that passes on what a talk settled (PassedOn.tla). The word is on  *)
(* record before anything is done with it. This module specifies:          *)
(*  - every run hears each word that was said to its work, or to the work  *)
(*    it is part of or tries again: once in its transcript and in the      *)
(*    order they were said, also over a crash and a change of model        *)
(*    (Articles 1 and 6)                                                   *)
(*  - a run asks its model nothing before it has heard what was said, and  *)
(*    does not end with a report while something waits to be heard         *)
(*  - a run that begins later is told them in its briefing, as a part of   *)
(*    what was agreed                                                      *)
(*  - when work ends and no crew spoke after a word, Theseus gets it, in   *)
(*    the commit that ends the work, or, where nobody ever talked with     *)
(*    Theseus, in the one that opens the first talk. Nobody says that it   *)
(*    was heard (Articles 3 and 5)                                         *)
(*  - a word decides nothing: it starts and stops nothing, and answers no  *)
(*    question that a crew asked (Article 1)                               *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    Tasks,       \* numbered in the order they are made; 1 is started already
    MaxWords,
    MaxRuns,     \* runs of all Tasks together
    MaxSteps,    \* model answers of one run, those of the run it goes on from included
    MaxCrashes

ASSUME Tasks \subseteq Nat \ {0} /\ 1 \in Tasks

None == 0

VARIABLES
    words,     \* ledger: words[w]: the Task it was said to. Append-only
    state,     \* ledger: state[t]: "none" | "started" | "stopped" | "ended"
    part,      \* ledger: part[t]: the Task whose crew split t off
    tries,     \* ledger: tries[t]: the ended Task that t tries again
    runs,      \* ledger: runs[r]: [task, log, open]. A run on the next model has the log so far
    asked,     \* ledger: runs that wait for the sovereign's answer
    talk,      \* ledger: somebody has opened a talk with Theseus
    passed,    \* ledger: words given to Theseus
    draft,     \* volatile: draft[t]: the briefing somebody writes, with the words on record then
    thinks,    \* volatile: thinks[r]: how many words there were when it asked its model, or Idle
    aboard,    \* volatile: runs with a process
    crashes

vars == <<words, state, part, tries, runs, asked, talk, passed, draft, thinks, aboard, crashes>>

NoDraft == [on |-> FALSE, ws |-> <<>>, upto |-> 0]
Idle == MaxWords + 1
R == DOMAIN runs

\* The Task, the one it is part of or tries again, and so on up
RECURSIVE Line(_)
Line(t) == {t} \cup (IF tries[t] # None THEN Line(tries[t])
                     ELSE IF part[t] # None THEN Line(part[t]) ELSE {})

RECURSIVE Under(_)
Under(t) == {t} \cup UNION {Under(u) : u \in {v \in Tasks : part[v] = t}}

\* The words of a log, in the order it has them
RECURSIVE Heard(_)
Heard(log) == IF log = <<>> THEN <<>> ELSE Head(log).ws \o Heard(Tail(log))
Range(s) == {s[i] : i \in DOMAIN s}

\* The words said to the line of t that are not in `had`, as a sequence
Waiting(t, had) ==
    LET waits(w) == words[w] \in Line(t) /\ w \notin had
    IN  SelectSeq([w \in 1..Len(words) |-> w], waits)
WaitsFor(r) == Waiting(runs[r].task, Range(Heard(runs[r].log)))

Entry(k, ws, upto) == [k |-> k, ws |-> ws, upto |-> upto]
Hears(ws) == IF ws = <<>> THEN <<>> ELSE <<Entry("heard", ws, Len(words))>>
Steps(log) == Cardinality({i \in DOMAIN log : log[i].k \in {"spoke", "silent"}})

\* A crew spoke after it heard w: in words of its own, or by its report
AnsweredIn(log, w) ==
    \E i, j \in DOMAIN log : i < j /\ w \in Range(log[i].ws) /\ log[j].k \in {"spoke", "report"}
Answered(w) == \E r \in R : AnsweredIn(runs[r].log, w)

\* Somebody may still hear what is said to t: it has not ended, and nobody stopped it
Takes(t) == state[t] = "started"

---------------------------------------------------------------------------
Init ==
    /\ words = <<>> /\ runs = <<>> /\ asked = {} /\ passed = {} /\ aboard = {} /\ crashes = 0
    /\ talk \in BOOLEAN
    /\ state = [t \in Tasks |-> IF t = 1 THEN "started" ELSE "none"]
    /\ part = [t \in Tasks |-> None] /\ tries = [t \in Tasks |-> None]
    /\ draft = [t \in Tasks |-> NoDraft]
    /\ thinks = [r \in 1..MaxRuns |-> Idle]

\* The sovereign says something to work that is open before them. What they say to other work goes
\* to Theseus at once (Conversation.tla)
Say(t) ==
    /\ Takes(t) /\ Len(words) < MaxWords
    /\ words' = Append(words, t)
    /\ UNCHANGED <<state, part, tries, runs, asked, passed, draft, thinks, aboard, crashes, talk>>

RunsOf(t) == {r \in R : runs[r].task = t}

\* The first run of a Task: its briefing is written from the ledger, and is on record a moment later
Write(t) ==
    /\ state[t] = "started" /\ RunsOf(t) = {} /\ ~draft[t].on /\ Len(runs) < MaxRuns
    /\ draft' = [draft EXCEPT ![t] = [on |-> TRUE, ws |-> Waiting(t, {}), upto |-> Len(words)]]
    /\ UNCHANGED <<words, state, part, tries, runs, asked, passed, thinks, aboard, crashes, talk>>

Begin(t) ==
    /\ draft[t].on /\ state[t] = "started" /\ RunsOf(t) = {} /\ Len(runs) < MaxRuns
    /\ runs' = Append(runs, [task |-> t, open |-> TRUE,
                             log |-> <<Entry("brief", draft[t].ws, draft[t].upto)>>])
    /\ aboard' = aboard \cup {Len(runs) + 1}
    /\ draft' = [draft EXCEPT ![t] = NoDraft]
    /\ UNCHANGED <<words, state, part, tries, asked, passed, thinks, crashes, talk>>

At(r) == r \in aboard /\ runs[r].open /\ state[runs[r].task] # "stopped"
Log(r, new) == runs' = [runs EXCEPT ![r].log = @ \o new]
Close(r, new, how) ==
    runs' = [runs EXCEPT ![r].log = @ \o new \o <<Entry(how, <<>>, Len(words))>>, ![r].open = FALSE]

\* Before its model is asked, the run takes in all that waits, in one commit
Request(r) ==
    /\ At(r) /\ r \notin asked /\ thinks[r] = Idle /\ Steps(runs[r].log) < MaxSteps
    /\ Log(r, Hears(WaitsFor(r)))
    /\ thinks' = [thinks EXCEPT ![r] = Len(words)]
    /\ UNCHANGED <<words, state, part, tries, asked, passed, draft, aboard, crashes, talk>>

\* The model has answered, in words or without, and what it did is on record
Step(r, how) ==
    /\ At(r) /\ r \notin asked /\ thinks[r] # Idle
    /\ Log(r, <<Entry(how, <<>>, thinks[r])>>)
    /\ thinks' = [thinks EXCEPT ![r] = Idle]
    /\ UNCHANGED <<words, state, part, tries, asked, passed, draft, aboard, crashes, talk>>

\* What it does asks the sovereign something. The step goes on once they have picked an answer
Ask(r) ==
    /\ At(r) /\ r \notin asked /\ thinks[r] # Idle /\ \A q \in R : q \notin asked
    /\ asked' = asked \cup {r}
    /\ UNCHANGED <<words, state, part, tries, runs, passed, draft, thinks, aboard, crashes, talk>>
Pick(r) ==
    /\ r \in asked
    /\ asked' = asked \ {r}
    /\ UNCHANGED <<words, state, part, tries, runs, passed, draft, thinks, aboard, crashes, talk>>

\* The crew reports. What was said meanwhile it hears first, instead of ending, unless it has no
\* step left to act on it
Report(r) ==
    /\ At(r) /\ r \notin asked /\ thinks[r] # Idle
    /\ LET waits == WaitsFor(r)
           step == <<Entry("spoke", <<>>, thinks[r])>>
       IN  IF waits # <<>> /\ Steps(runs[r].log) + 1 < MaxSteps
           THEN Log(r, step \o Hears(waits)) /\ UNCHANGED aboard
           ELSE Close(r, step, "report") /\ aboard' = aboard \ {r}
    /\ thinks' = [thinks EXCEPT ![r] = Idle]
    /\ UNCHANGED <<words, state, part, tries, asked, passed, draft, crashes, talk>>

\* Its steps or its money ran out, or its last model failed
CutShort(r) ==
    /\ At(r) /\ r \notin asked
    /\ Close(r, <<>>, "cut") /\ aboard' = aboard \ {r}
    /\ thinks' = [thinks EXCEPT ![r] = Idle]
    /\ UNCHANGED <<words, state, part, tries, asked, passed, draft, crashes, talk>>

\* Its model failed: a run on the next one goes on from the log so far
NextModel(r) ==
    /\ At(r) /\ r \notin asked /\ Len(runs) < MaxRuns
    /\ runs' = Append([runs EXCEPT ![r].log = Append(@, Entry("cut", <<>>, Len(words))),
                                   ![r].open = FALSE],
                      [task |-> runs[r].task, open |-> TRUE, log |-> runs[r].log])
    /\ aboard' = (aboard \ {r}) \cup {Len(runs) + 1}
    /\ thinks' = [thinks EXCEPT ![r] = Idle]
    /\ UNCHANGED <<words, state, part, tries, asked, passed, draft, crashes, talk>>

Unused(t) == state[t] = "none" /\ \A u \in Tasks : u < t => state[u] # "none"

\* A crew splits off a part, which is started with it (Parts.tla)
Split(r, u) ==
    /\ At(r) /\ r \notin asked /\ thinks[r] # Idle /\ Unused(u)
    /\ part' = [part EXCEPT ![u] = runs[r].task]
    /\ state' = [state EXCEPT ![u] = "started"]
    /\ UNCHANGED <<words, tries, runs, asked, passed, draft, thinks, aboard, crashes, talk>>

\* The sovereign stops work with its parts. A question it asked is closed by that
Stop(t) ==
    /\ state[t] = "started" /\ part[t] = None
    /\ state' = [u \in Tasks |-> IF u \in Under(t) /\ state[u] = "started" THEN "stopped" ELSE state[u]]
    /\ asked' = {r \in asked : runs[r].task \notin Under(t)}
    /\ UNCHANGED <<words, part, tries, runs, passed, draft, thinks, aboard, crashes, talk>>
Halt(r) ==
    /\ runs[r].open /\ state[runs[r].task] = "stopped"
    /\ Close(r, <<>>, "cut") /\ aboard' = aboard \ {r}
    /\ thinks' = [thinks EXCEPT ![r] = Idle]
    /\ UNCHANGED <<words, state, part, tries, asked, passed, draft, crashes, talk>>

\* The words of a Task after which no crew spoke, once it is over
Left(t) == {w \in DOMAIN words : words[w] = t /\ ~Answered(w)}

\* The work is over: its own run and its parts. In the same commit Theseus gets the words after
\* which no crew spoke, if there is a talk
Settle(t) ==
    /\ state[t] \in {"started", "stopped"}
    /\ RunsOf(t) # {} \/ state[t] = "stopped"
    /\ \A r \in RunsOf(t) : ~runs[r].open
    /\ \A u \in Tasks : part[u] = t => state[u] = "ended"
    /\ state' = [state EXCEPT ![t] = "ended"]
    /\ passed' = IF talk THEN passed \cup Left(t) ELSE passed
    /\ draft' = [draft EXCEPT ![t] = NoDraft]
    /\ UNCHANGED <<words, part, tries, runs, asked, thinks, aboard, crashes, talk>>

\* The first talk is opened. What was said to work that is over by then, and reached nobody, is the
\* first thing in it
Open ==
    /\ ~talk /\ talk' = TRUE
    /\ passed' = passed \cup UNION {Left(t) : t \in {u \in Tasks : state[u] = "ended"}}
    /\ UNCHANGED <<words, state, part, tries, runs, asked, draft, thinks, aboard, crashes>>

\* The sovereign has ended work tried again: what they started, or a part of work under way that
\* another part waits for (Dispatch.tla StartParts). The new try is part of the same work
Again(t, u) ==
    /\ state[t] = "ended"
    /\ part[t] # None => state[part[t]] = "started"
    /\ Unused(u) /\ \A v \in Tasks : tries[v] # t
    /\ state' = [state EXCEPT ![u] = "started"]
    /\ tries' = [tries EXCEPT ![u] = t]
    /\ part' = [part EXCEPT ![u] = part[t]]
    /\ UNCHANGED <<words, runs, asked, passed, draft, thinks, aboard, crashes, talk>>

\* Only the ledger is left. A run that was open is taken up again, and asks its model anew
Crash ==
    /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1
    /\ aboard' = {} /\ draft' = [t \in Tasks |-> NoDraft]
    /\ thinks' = [r \in 1..MaxRuns |-> IF r \in asked THEN thinks[r] ELSE Idle]
    /\ UNCHANGED <<words, state, part, tries, runs, asked, passed, talk>>
Resume(r) ==
    /\ runs[r].open /\ r \notin aboard /\ state[runs[r].task] = "started"
    /\ aboard' = aboard \cup {r}
    /\ UNCHANGED <<words, state, part, tries, runs, asked, passed, draft, thinks, crashes, talk>>

Works(r) == \/ Request(r) \/ Step(r, "spoke") \/ Step(r, "silent") \/ Report(r) \/ CutShort(r)
            \/ Halt(r) \/ Resume(r)
Next ==
    \/ \E t \in Tasks : Say(t) \/ Write(t) \/ Begin(t) \/ Stop(t) \/ Settle(t)
    \/ \E r \in R : Works(r) \/ NextModel(r) \/ Ask(r) \/ Pick(r) \/ \E u \in Tasks : Split(r, u)
    \/ \E t, u \in Tasks : Again(t, u)
    \/ Open \/ Crash

Spec == Init /\ [][Next]_vars

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ Len(words) <= MaxWords /\ Range(words) \subseteq Tasks /\ Len(runs) <= MaxRuns
    /\ state \in [Tasks -> {"none", "started", "stopped", "ended"}]
    /\ part \in [Tasks -> Tasks \cup {None}] /\ tries \in [Tasks -> Tasks \cup {None}]
    /\ asked \subseteq R /\ aboard \subseteq R /\ passed \subseteq DOMAIN words
    /\ thinks \in [1..MaxRuns -> 0..Idle] /\ crashes \in 0..MaxCrashes
    /\ talk \in BOOLEAN /\ (passed # {} => talk)

\* A transcript has each word once, and the words in the order they were said
HeardOnceInOrder ==
    \A r \in R : LET ws == Heard(runs[r].log) IN \A i, j \in DOMAIN ws : i < j => ws[i] < ws[j]

\* A run hears what was said to its own line, and nothing else
OnlyItsWork == \A r \in R : \A w \in Range(Heard(runs[r].log)) : words[w] \in Line(runs[r].task)

\* When a model was asked, a briefing written, or a report taken, nothing said until then was left
\* out. A report is taken with words left only when the run had no step left
NothingSkipped ==
    \A r \in R : \A i \in DOMAIN runs[r].log :
        LET log == runs[r].log
            before == Range(Heard(SubSeq(log, 1, i)))
        IN  log[i].k \in {"brief", "spoke", "silent"} \/ (log[i].k = "report" /\ Steps(log) < MaxSteps)
            => \A w \in 1..log[i].upto : words[w] \in Line(runs[r].task) => w \in before

\* Work that has ended leaves no word without an answer: a crew spoke after it, or Theseus has it,
\* once there is a talk
NobodyLeftWaiting ==
    \A w \in DOMAIN words : (state[words[w]] = "ended" /\ talk) => Answered(w) \/ w \in passed

Invariants == TypeOK /\ HeardOnceInOrder /\ OnlyItsWork /\ NothingSkipped /\ NobodyLeftWaiting

\* What was said stays, and what a run heard stays
OnRecord ==
    [][/\ Len(words') >= Len(words) /\ SubSeq(words', 1, Len(words)) = words
       /\ passed \subseteq passed'
       /\ \A r \in R : /\ Len(runs'[r].log) >= Len(runs[r].log)
                       /\ SubSeq(runs'[r].log, 1, Len(runs[r].log)) = runs[r].log]_vars

\* Theseus gets no word that a crew has answered
NotPretended == [][\A w \in passed' \ passed : ~Answered(w)]_vars

\* To say something decides nothing
DecidesNothing ==
    [][words' # words => UNCHANGED <<state, part, tries, runs, asked, passed, talk>>]_vars

=============================================================================
