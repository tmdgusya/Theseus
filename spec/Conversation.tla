---------------------------- MODULE Conversation ----------------------------
(***************************************************************************)
(* Talking with Theseus.                                                   *)
(*                                                                         *)
(* A conversation is one append-only log in the ledger: what the sovereign *)
(* said, and what became of the work Theseus offered while answering. Each *)
(* message gets one reply, an agent loop of its own (AgentLoop.tla). While *)
(* it answers, Theseus reads and may offer Tasks; it does no work and      *)
(* decides nothing. This module specifies:                                 *)
(*  - every message is settled once: answered, failed or stopped, in the   *)
(*    order said, one reply at a time, across crashes                      *)
(*  - an offered Task sails only after the sovereign started it, once;     *)
(*    "not yet" leaves the offer open (Charter Articles 1 and 6)           *)
(*  - when they want offered work changed, Theseus offers it anew. The     *)
(*    newer offer takes the place of the one it names, and of one with the *)
(*    same title, in the commit that makes it: from then on nobody can     *)
(*    start the older one, no order either. An offer that is only other    *)
(*    work stays open, and work that started stays started (Article 1)     *)
(*  - the sovereign may consent ahead of time: the mode "yolo" is a        *)
(*    standing order, under which offers made after it start by            *)
(*    themselves. Only the sovereign gives or ends it, it lasts for one     *)
(*    session of the bridge, and every start is the sovereign's own or     *)
(*    covered by an order in force when it was made                        *)
(*  - what they stopped starts again only by a pick of theirs, whatever    *)
(*    the mode: no order covers an offer that brings it back               *)
(*  - how started work ended comes back into the conversation, in the same *)
(*    commit that ends it (Article 5)                                      *)
(*  - work goes on after a crash without being asked for again, until the  *)
(*    sovereign stops it, at sea or not; stopped work never sails again,   *)
(*    and it comes back as stopped unless its crew had finished first      *)
(*    (Articles 1 and 5)                                                   *)
(*  - ended work may be tried again, once, at the sovereign's word: a Task *)
(*    of its own, that serves what the first did (Articles 1 and 2)        *)
(*  - talking about a petition leaves it open; only the sovereign answers  *)
(*    it (Article 1). A change to the World is talked over in the same way *)
(*                                                                         *)
(* What the bridge itself can do (send crews, dream, change a setting) and *)
(* Theseus offers in an answer is ConversationActs.tla, which extends this *)
(* module.                                                                 *)
(*                                                                         *)
(* Several processes may answer, one at a time: the bridge whose mode this  *)
(* is, another bridge, a `theseus say`. A standing order is the bridge's    *)
(* own: it covers what the bridge's own answers offered, once they are over *)
(*                                                                         *)
(* A reply's own steps (turns, scripts) are AgentLoop's and Journal's. An   *)
(* attempt at it may fail and be made again with another model; until then  *)
(* the reply is neither answered nor failed.                                *)
(*                                                                         *)
(* Work may split into parts; what a pick covers of them is Parts.tla's.    *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxMessages,  \* messages the sovereign says
          Tasks,        \* Tasks Theseus may offer
          MaxNotYet,    \* "not yet" answers, to keep the log finite
          MaxCrashes,
          MaxStops,     \* Tasks the sovereign may stop
          Modes,        \* autonomy modes; "yolo" is the one that starts offers
          Configured,   \* the mode a session of the bridge opens in, as the sovereign set it
          MaxChanges,   \* times the sovereign changes the mode
          Others,       \* who else may answer: "other", another bridge or a `theseus say`
          Retries,      \* 1 if an attempt may fail and be made again, 0 to leave that out
          Ordered,      \* Tasks the sovereign may order outright
          Discussed,    \* Tasks a message may be about, {} to leave that out
          SameTitle,    \* the Tasks among those that have the same title
          Petitions     \* 1 if they may answer the petition that waits, 0 to leave it be

VARIABLES log,       \* append-only: what was said and what became of offers
          reply,     \* reply[i], for a "said" entry i of the log: "none", "open", "between" a
                     \* failed attempt and the next, "last" for that one, or how it settled
          offer,     \* offer[t]: "none" | "offered" | "replaced" | "started" | "sailing" | "ended"
          from,      \* from[t]: the message whose reply offered t, 0 before
          giver,     \* giver[t]: who gave the answer that offered t: "bridge" | "other", "nobody" before
          petition,  \* who answered an open petition: "nobody" until someone does
          talking,   \* volatile: who drives the open reply, or "nobody"
          aboard,    \* volatile: started Tasks a process sails
          stopped,   \* Tasks the sovereign stopped, as the ledger holds it
          told,      \* told[t]: what the conversation was told of t's end: "none" | "worked" | "stopped"
          again,     \* again[t]: the Task that tries t's work once more, 0 if none does
          newer,     \* newer[t]: the offer that took the place of t's, 0 if none did
          crashes,
          orders,    \* append-only: every mode set, by whom; the last one is in force
          since,     \* since[t]: the standing order in force when t was offered, 0 without one
          startedBy, \* startedBy[t]: 0 the sovereign's own start, k the order that covered it
          startedAt  \* startedAt[t]: the standing order in force when t was started, 0 without one

vars == <<log, reply, offer, from, giver, petition, talking, aboard, stopped, told, again, newer, crashes, orders, since, startedBy, startedAt>>
standing == <<orders, giver, since, startedBy, startedAt>>

Entry(kind, task) == [kind |-> kind, task |-> task]
Said(l) == {i \in 1..Len(l) : l[i].kind = "said"}
Of(kind, t) == {i \in 1..Len(log) : log[i] = Entry(kind, t)}
Settled == {"answered", "failed", "stopped"}
Answering == {i \in Said(log) : reply[i] \in {"open", "last"}}
Between == {i \in Said(log) : reply[i] = "between"}
Open == Answering \cup Between
Answerers == {"bridge"} \cup Others
Waiting == {i \in Said(log) : reply[i] = "none"}
Mode == orders[Len(orders)].to
Standing == IF Mode = "yolo" THEN Len(orders) ELSE 0
Changes == Cardinality({k \in 1..Len(orders) : orders[k].how = "change"})
Entries == 1..(MaxMessages + MaxNotYet + 2 * Cardinality(Tasks))
NoTask == 0

---------------------------------------------------------------------------
Init ==
    /\ log = <<>>
    /\ reply = [i \in Entries |-> "none"]
    /\ offer = [t \in Tasks |-> "none"]
    /\ from = [t \in Tasks |-> 0]
    /\ giver = [t \in Tasks |-> "nobody"]
    /\ petition = "nobody"
    /\ talking = "nobody"
    /\ aboard = {}
    /\ stopped = {}
    /\ told = [t \in Tasks |-> "none"]
    /\ again = [t \in Tasks |-> NoTask]
    /\ newer = [t \in Tasks |-> NoTask]
    /\ crashes = 0
    /\ orders = <<[to |-> Configured, who |-> "sovereign", how |-> "session"]>>
    /\ since = [t \in Tasks |-> 0]
    /\ startedBy = [t \in Tasks |-> 0]
    /\ startedAt = [t \in Tasks |-> 0]

\* The sovereign says something, also while Theseus is still answering, also about a petition or
\* a piece of work. That changes neither. What is said to a crew at work is in Words.tla; what no
\* crew answered of it comes here when the work ends, as a message about that work
Say ==
    /\ Cardinality(Said(log)) < MaxMessages
    /\ \E t \in {NoTask} \cup {u \in Discussed : offer[u] # "none"} :
         log' = Append(log, Entry("said", t))
    /\ UNCHANGED <<reply, offer, from, petition, talking, aboard, stopped, told, again, newer, crashes, standing>>

\* The oldest message without a reply gets one, once the reply before it is settled
ReplyStart(i) ==
    /\ i \in Waiting /\ Open = {} /\ talking = "nobody"
    /\ \A j \in Waiting : i <= j
    /\ reply' = [reply EXCEPT ![i] = "open"]
    /\ talking' \in Answerers
    /\ UNCHANGED <<log, offer, from, petition, aboard, stopped, told, again, newer, crashes, standing>>

\* After a crash the open reply goes on from its transcript, whoever takes it up; it is never
\* begun again
ReplyResume ==
    /\ Open # {} /\ talking = "nobody"
    /\ talking' \in Answerers
    /\ UNCHANGED <<log, reply, offer, from, petition, aboard, stopped, told, again, newer, crashes, standing>>

\* An attempt at the reply failed, and there is another model to try
AttemptFails ==
    /\ Retries > 0 /\ talking # "nobody"
    /\ \E i \in Open : reply[i] = "open" /\ reply' = [reply EXCEPT ![i] = "between"]
    /\ UNCHANGED <<log, offer, from, petition, talking, aboard, stopped, told, again, newer, crashes, standing>>

\* The next attempt goes on from what the one before had done
Retry ==
    /\ talking # "nobody"
    /\ \E i \in Between : reply' = [reply EXCEPT ![i] = "last"]
    /\ UNCHANGED <<log, offer, from, petition, talking, aboard, stopped, told, again, newer, crashes, standing>>

\* Started, and not ended yet
AtWork(t) == offer[t] \in {"started", "sailing"}
Twins(t) == IF t \in SameTitle THEN SameTitle \ {t} ELSE {}

\* While answering, Theseus offers a Task, in the place of the open offers it names and of one with
\* the same title, which it may have forgotten to name. One that merely looks alike stays open: to
\* close other work without a word would lose it, and to leave it open starts nothing. Work under
\* way has no offer to replace; Theseus does not offer it a second time
Propose(t) ==
    /\ talking # "nobody" /\ Answering # {} /\ offer[t] = "none"
    /\ \A u \in Twins(t) : ~AtWork(u)
    /\ \E named \in SUBSET {u \in Tasks : offer[u] = "offered"} :
         LET old == named \cup {u \in Twins(t) : offer[u] = "offered"} IN
         /\ offer' = [u \in Tasks |-> IF u = t THEN "offered" ELSE IF u \in old THEN "replaced" ELSE offer[u]]
         /\ newer' = [u \in Tasks |-> IF u \in old THEN t ELSE newer[u]]
    /\ from' = [from EXCEPT ![t] = CHOOSE i \in Answering : TRUE]
    /\ giver' = [giver EXCEPT ![t] = talking]
    /\ since' = [since EXCEPT ![t] = Standing]
    /\ UNCHANGED <<log, reply, petition, talking, aboard, stopped, told, again, crashes, orders, startedBy, startedAt>>

\* The reply's loop ended: with an answer, for want of a model or budget, or stopped by the sovereign
ReplyEnd(how) ==
    /\ talking # "nobody" /\ Answering # {}
    /\ reply' = [i \in Entries |-> IF i \in Open THEN how ELSE reply[i]]
    /\ talking' = "nobody"
    /\ UNCHANGED <<log, offer, from, petition, aboard, stopped, told, again, newer, crashes, standing>>

\* The sovereign starts an offered Task
Start(t) ==
    /\ offer[t] = "offered"
    /\ offer' = [offer EXCEPT ![t] = "started"]
    /\ log' = Append(log, Entry("started", t))
    /\ startedAt' = [startedAt EXCEPT ![t] = Standing]
    /\ UNCHANGED <<reply, from, petition, talking, aboard, stopped, told, again, newer, crashes, orders, giver, since, startedBy>>

\* The work of t's title that was started last was stopped
LastStart(t) == CHOOSE i \in Of("started", t) : TRUE
TwinStopped(t) ==
    \E u \in Twins(t) \cap stopped :
      \A v \in Twins(t) \ {u} : Of("started", v) # {} => LastStart(v) < LastStart(u)

\* The offer t may bring back work that the sovereign stopped: it answers a message about that work,
\* has its title, or took the place of such an offer
RECURSIVE BringsBack(_)
BringsBack(t) ==
    \/ from[t] # 0 /\ log[from[t]].kind = "said" /\ log[from[t]].task \in stopped
    \/ TwinStopped(t)
    \/ \E u \in Tasks : newer[u] = t /\ BringsBack(u)

\* The standing order in force covers t: an answer of the bridge's own session offered it after the
\* order was given, that answer is over, and the sovereign neither stopped it nor said "not yet",
\* and has not stopped that work before
Covered(t) ==
    /\ Mode = "yolo" /\ since[t] = Standing /\ Of("not_yet", t) = {}
    /\ giver[t] = "bridge"
    /\ reply[from[t]] \in Settled \ {"stopped"}
    /\ ~BringsBack(t)

\* Theseus starts an offered Task under the sovereign's standing order
StartByOrder(t) ==
    /\ offer[t] = "offered" /\ Covered(t)
    /\ offer' = [offer EXCEPT ![t] = "started"]
    /\ log' = Append(log, Entry("started", t))
    /\ startedBy' = [startedBy EXCEPT ![t] = Len(orders)]
    /\ startedAt' = [startedAt EXCEPT ![t] = Standing]
    /\ UNCHANGED <<reply, from, petition, talking, aboard, stopped, told, again, newer, crashes, orders, giver, since>>

\* The sovereign sets the mode: the order before it is over at once.  How a key press gets here,
\* and that Shift+Tab asks before yolo, is BeforeYolo.tla
SetMode(m) ==
    /\ Changes < MaxChanges /\ m # Mode
    /\ orders' = Append(orders, [to |-> m, who |-> "sovereign", how |-> "change"])
    /\ UNCHANGED <<log, reply, offer, from, petition, talking, aboard, stopped, told, again, newer, crashes, giver, since, startedBy, startedAt>>

\* The sovereign orders work outright: the Task and the line that says they started it are one
\* commit. The first goal's Task is ordered so when they agree to its card (Genesis.tla CreateTask)
Order(t) ==
    /\ t \in Ordered /\ offer[t] = "none"
    /\ offer' = [offer EXCEPT ![t] = "started"]
    /\ log' = Append(log, Entry("started", t))
    /\ from' = [from EXCEPT ![t] = Len(log')]
    /\ since' = [since EXCEPT ![t] = Standing]
    /\ startedAt' = [startedAt EXCEPT ![t] = Standing]
    /\ UNCHANGED <<reply, petition, talking, aboard, stopped, told, again, newer, crashes, orders, giver, startedBy>>

\* The sovereign does not start it for now: that is written down, and the offer stays open
NotYet(t) ==
    /\ offer[t] = "offered"
    /\ Cardinality({i \in 1..Len(log) : log[i].kind = "not_yet"}) < MaxNotYet
    /\ log' = Append(log, Entry("not_yet", t))
    /\ UNCHANGED <<reply, offer, from, petition, talking, aboard, stopped, told, again, newer, crashes, standing>>

\* The sovereign stops started work that has not ended, whether or not a crew is at it now. It is
\* written down before anything is done about it, so a process that dies in between leaves it
\* stopped; a crew at sea hears of it and comes back
Stop(t) ==
    /\ offer[t] \in {"started", "sailing"} /\ t \notin stopped
    /\ Cardinality(stopped) < MaxStops
    /\ stopped' = stopped \cup {t}
    /\ UNCHANGED <<log, reply, offer, from, petition, talking, aboard, told, again, newer, crashes, standing>>

\* A crew takes up a started Task, or takes it up again after a crash: nobody has to ask twice
Sail(t) ==
    /\ offer[t] \in {"started", "sailing"} /\ t \notin aboard /\ t \notin stopped
    /\ offer' = [offer EXCEPT ![t] = "sailing"]
    /\ aboard' = aboard \cup {t}
    /\ UNCHANGED <<log, reply, from, petition, talking, stopped, told, again, newer, crashes, standing>>

\* The Task's work ended, whatever its status; the conversation is told in the same commit.
\* Stopped work ends without a crew too: none will take it up again
End(t) ==
    /\ offer[t] \in {"started", "sailing"}
    /\ t \in aboard \/ t \in stopped
    /\ offer' = [offer EXCEPT ![t] = "ended"]
    /\ log' = Append(log, Entry("ended", t))
    /\ aboard' = aboard \ {t}
    /\ \E how \in (IF t \in stopped THEN {"stopped"} ELSE {})
                 \cup (IF offer[t] = "sailing" THEN {"worked"} ELSE {}) :
         told' = [told EXCEPT ![t] = how]
    /\ UNCHANGED <<reply, from, petition, talking, stopped, again, newer, crashes, standing>>

\* The sovereign has ended work tried again. What ended stays as it is: the new try is another
\* Task, which they start by asking for it
Again(t, u) ==
    /\ offer[t] = "ended" /\ again[t] = NoTask /\ offer[u] = "none"
    /\ again' = [again EXCEPT ![t] = u]
    /\ offer' = [offer EXCEPT ![u] = "started"]
    /\ from' = [from EXCEPT ![u] = from[t]]
    /\ log' = Append(log, Entry("started", u))
    /\ since' = [since EXCEPT ![u] = Standing]
    /\ startedAt' = [startedAt EXCEPT ![u] = Standing]
    /\ UNCHANGED <<reply, petition, talking, aboard, stopped, told, newer, crashes, orders, giver, startedBy>>

\* The sovereign answers the petition, whether or not it was talked over
AnswerPetition ==
    /\ petition = "nobody" /\ Petitions > 0
    /\ petition' = "sovereign"
    /\ UNCHANGED <<log, reply, offer, from, talking, aboard, stopped, told, again, newer, crashes, standing>>

\* The process dies: what is in the ledger stays. The session and its mode are over; the next
\* one opens in the configured mode, as an order of its own
Crash ==
    /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1
    /\ talking' = (IF talking = "bridge" THEN "nobody" ELSE talking) /\ aboard' = {}
    /\ orders' = Append(orders, [to |-> Configured, who |-> "sovereign", how |-> "session"])
    /\ UNCHANGED <<log, reply, offer, from, petition, stopped, told, again, newer, giver, since, startedBy, startedAt>>

\* Whoever else was answering dies; the bridge, its mode and its crews go on
OtherDies ==
    /\ talking = "other" /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1
    /\ talking' = "nobody"
    /\ UNCHANGED <<log, reply, offer, from, petition, aboard, stopped, told, again, newer, standing>>

System ==
    \/ \E i \in Said(log) : ReplyStart(i)
    \/ ReplyResume \/ AttemptFails \/ Retry
    \/ \E how \in Settled : ReplyEnd(how)
    \/ \E t \in Tasks : Sail(t) \/ End(t) \/ StartByOrder(t)

Sovereign ==
    \/ Say \/ AnswerPetition
    \/ \E t \in Tasks : Start(t) \/ Order(t) \/ NotYet(t) \/ Stop(t)
    \/ \E t \in Tasks : \E u \in Tasks : Again(t, u)
    \/ \E m \in Modes : SetMode(m)

Next == System \/ Sovereign \/ Crash \/ OtherDies \/ \E t \in Tasks : Propose(t)

\* Every state may rest: nothing obliges the sovereign to speak
Talks == WF_vars((\E i \in Said(log) : ReplyStart(i)) \/ ReplyResume)
Ends == WF_vars(Retry \/ \E how \in Settled : ReplyEnd(how))
Works == \A t \in Tasks : WF_vars(Sail(t)) /\ WF_vars(End(t))
Safety == Init /\ [][Next]_vars
Spec == Safety /\ Talks /\ Ends /\ Works

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ \A i \in 1..Len(log) :
         /\ log[i].kind \in {"said", "started", "not_yet", "ended"}
         /\ log[i].kind = "said" => log[i].task \in {NoTask} \cup Discussed
         /\ log[i].kind # "said" => log[i].task \in Tasks
    /\ \A i \in Entries : reply[i] \in Settled \cup {"none", "open", "between", "last"}
    /\ \A i \in Entries : reply[i] # "none" => i \in Said(log)
    /\ \A t \in Tasks : offer[t] \in {"none", "offered", "replaced", "started", "sailing", "ended"}
    /\ newer \in [Tasks -> Tasks \cup {NoTask}]
    /\ talking \in Answerers \cup {"nobody"} /\ giver \in [Tasks -> Answerers \cup {"nobody"}]
    /\ stopped \subseteq {t \in Tasks : offer[t] \in {"started", "sailing", "ended"}}
    /\ told \in [Tasks -> {"none", "worked", "stopped"}]
    /\ again \in [Tasks -> Tasks \cup {NoTask}]
    /\ \A k \in 1..Len(orders) : orders[k].to \in Modes
    /\ \A t \in Tasks : {since[t], startedBy[t], startedAt[t]} \subseteq 0..Len(orders)

\* One reply at a time, and a process drives one only while it is open
OneReplyAtATime == Cardinality(Open) <= 1 /\ (talking # "nobody" => Open # {})

\* A message is taken up only once every message before it is settled
AnsweredInOrder ==
    \A i, j \in Said(log) : (i < j /\ reply[j] # "none") => reply[i] \in Settled

\* An offer comes from a reply to a message, and ordered work from the order itself, which is the
\* line that started it, or that started what it tries again (Article 2: no orphan work)
OfferIsTraced ==
    \A t \in Tasks : offer[t] # "none" =>
      \/ from[t] \in Said(log) /\ reply[from[t]] # "none"
      \/ from[t] \in UNION {Of("started", u) : u \in Ordered}

\* No work without a start in the log, and none started twice
NoWorkUnasked ==
    \A t \in Tasks :
      Cardinality(Of("started", t)) = IF offer[t] \in {"started", "sailing", "ended"} THEN 1 ELSE 0

\* An offer whose place a newer one took never starts, by nobody's word and by no order, and the
\* newer one is known (NoWorkUnasked: there is no start in the log either)
ReplacedIsClosed ==
    \A t \in Tasks :
      /\ (offer[t] = "replaced") = (newer[t] # NoTask)
      /\ offer[t] = "replaced" =>
           /\ t \notin aboard /\ startedAt[t] = 0 /\ startedBy[t] = 0
           /\ offer[newer[t]] # "none" /\ from[t] <= from[newer[t]]

\* No two cards offer work of the same title, nor does one offer what a crew was sent to by another
OneCardForOneTitle ==
    \A t, u \in SameTitle :
      (t # u /\ offer[t] = "offered" /\ giver[u] # "nobody") => offer[u] \in {"replaced", "ended"}

\* Every start is the sovereign's own, or covered by a standing order of theirs: a yolo that was
\* in force when the work started and was already in force when it was offered
EveryStartCovered ==
    \A t \in Tasks : startedBy[t] # 0 =>
      /\ orders[startedBy[t]].to = "yolo"
      /\ orders[startedBy[t]].who = "sovereign"
      /\ startedAt[t] = startedBy[t]
      /\ since[t] = startedBy[t]

\* A standing order never starts what the sovereign said "not yet" to
NotYetHolds == \A t \in Tasks : startedBy[t] # 0 => Of("not_yet", t) = {}

\* Nor what an answer offered that they stopped, or may still stop because it is not over: not
\* between a failed attempt and the next one either, however long that takes
StoppedAnswerWaits ==
    \A t \in Tasks : startedBy[t] # 0 => reply[from[t]] \in Settled \ {"stopped"}

\* Nor what anyone else's answer offered: the sovereign gave the order in one bridge, and there
OwnAnswersOnly == \A t \in Tasks : startedBy[t] # 0 => giver[t] = "bridge"

\* Theseus never sets its own mode
ModeOnlyBySovereign == \A k \in 1..Len(orders) : orders[k].who = "sovereign"

\* A session opens in the configured mode: yolo never comes back by itself
SessionOpensAsConfigured ==
    \A k \in 1..Len(orders) : orders[k].how = "session" => orders[k].to = Configured

\* Ended work is in the conversation, once, after its start
ResultTold ==
    \A t \in Tasks :
      /\ Cardinality(Of("ended", t)) = IF offer[t] = "ended" THEN 1 ELSE 0
      /\ \A i \in Of("ended", t) : \E j \in Of("started", t) : j < i

\* What it is told is how it ended: as stopped only if the sovereign stopped it, and never as
\* worked when no crew set out
StoppedToldAsStopped ==
    \A t \in Tasks :
      /\ (told[t] = "none") = (offer[t] # "ended")
      /\ told[t] = "stopped" => t \in stopped

\* A second try follows work that ended, answers the same message, and is the only one
TriedAgainOnce ==
    \A t \in Tasks : again[t] # NoTask =>
      /\ offer[t] = "ended" /\ from[again[t]] = from[t]
      /\ \A u \in Tasks : again[u] = again[t] => u = t

\* Talking decides nothing: only the sovereign answers a petition
TalkDecidesNothing == petition # "theseus"

Invariants == TypeOK /\ OneReplyAtATime /\ AnsweredInOrder /\ OfferIsTraced
              /\ NoWorkUnasked /\ ReplacedIsClosed /\ OneCardForOneTitle /\ ResultTold /\ StoppedToldAsStopped
              /\ TriedAgainOnce /\ TalkDecidesNothing
              /\ EveryStartCovered /\ NotYetHolds /\ StoppedAnswerWaits /\ OwnAnswersOnly
              /\ ModeOnlyBySovereign /\ SessionOpensAsConfigured

LogAppendOnly ==
    [][ /\ Len(log) <= Len(log')
        /\ SubSeq(log', 1, Len(log)) = log ]_vars

OrdersAppendOnly ==
    [][ /\ Len(orders) <= Len(orders')
        /\ SubSeq(orders', 1, Len(orders)) = orders ]_vars

\* An offer closes only because it is started or because a newer offer names it: other work stays
\* open. What was replaced stays so
OffersCloseForAReason ==
    [][ \A t \in Tasks :
          /\ (offer[t] = "offered" /\ offer'[t] = "replaced") =>
               /\ newer'[t] # NoTask /\ offer[newer'[t]] = "none" /\ offer'[newer'[t]] = "offered"
          /\ offer[t] = "offered" => offer'[t] \in {"offered", "replaced", "started"}
          /\ offer[t] = "replaced" => offer'[t] = "replaced" /\ newer'[t] = newer[t] ]_vars

\* The mode changes only by the sovereign's step, or because the session is over
ModeSteps == [][orders' # orders => Crash \/ \E m \in Modes : SetMode(m)]_vars

\* What the sovereign stopped does not start again under an order: they pick it, in every mode
StoppedNeedsAPick ==
    [][\A t \in Tasks : startedBy'[t] # startedBy[t] => ~BringsBack(t)]_vars

\* A settled reply is final
RepliesFinal == [][\A i \in Entries : reply[i] \in Settled => reply'[i] = reply[i]]_vars

\* A stop is final, and no crew takes stopped work up, also after a crash (Article 1)
StoppedStaysAshore ==
    [][ /\ stopped \subseteq stopped'
        /\ \A t \in stopped : t \in aboard' => t \in aboard ]_vars

\* Stopping one Task leaves the others at sea: a crew comes back only when its own work ended
\* or the process died
OneStopStopsOne ==
    [][\A t \in aboard : t \notin aboard' => offer'[t] = "ended" \/ crashes' # crashes]_vars

\* No crew sets out on work the sovereign stopped before one did
NoSailAfterStop ==
    [][\A t \in stopped : offer[t] = "started" => offer'[t] \in {"started", "ended"}]_vars

\* No message is left without an outcome, and started work always comes back: again and again there
\* is a moment at which nothing waits. Messages and Tasks are few and never leave the log, and what
\* settled or ended stays so (LogAppendOnly, RepliesFinal, NoWorkUnasked), so this says that every
\* message is settled and every started Task ends. Said once for all of them, and not with a "~>"
\* for each, it takes TLC a seventh of the time
NothingLeftWaiting ==
    []<>(/\ Waiting \cup Open = {}
         /\ \A t \in Tasks : offer[t] \notin {"started", "sailing"})

=============================================================================
