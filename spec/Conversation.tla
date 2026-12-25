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
(*  - the sovereign may also order work outright, without an offer: it is  *)
(*    written into the conversation as started, and ends there like any    *)
(*    other (Articles 2 and 5)                                             *)
(*  - an offered Task sails only after the sovereign started it, once;     *)
(*    "not yet" leaves the offer open (Charter Articles 1 and 6)           *)
(*  - how started work ended comes back into the conversation, in the same *)
(*    commit that ends it (Article 5)                                      *)
(*  - the sovereign may stop started work, at sea or not; no crew sets out *)
(*    on it after that, and it comes back as stopped unless its crew had   *)
(*    finished first (Articles 1 and 5)                                    *)
(*  - talking about a petition leaves it open; only the sovereign answers  *)
(*    it (Article 1)                                                       *)
(*                                                                         *)
(* What the bridge itself can do (send crews, dream, change a setting) and *)
(* Theseus offers in an answer is ConversationActs.tla, which extends this *)
(* module.                                                                 *)
(*                                                                         *)
(* A reply's own steps (turns, scripts, retries down a model chain) are    *)
(* AgentLoop's, Journal's and Dispatch's; here a reply is open or settled. *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxMessages,  \* messages the sovereign says
          Tasks,        \* Tasks Theseus may offer
          MaxNotYet,    \* "not yet" answers, to keep the log finite
          MaxCrashes,
          MaxStops,     \* Tasks the sovereign may stop
          Ordered       \* Tasks the sovereign may order outright

VARIABLES log,       \* append-only: what was said and what became of offers
          reply,     \* reply[i], for a "said" entry i of the log
          offer,     \* offer[t]: "none" | "offered" | "started" | "sailing" | "ended"
          from,      \* from[t]: the entry t comes from, 0 before: the message whose reply
                     \* offered it, or the sovereign's own order
          petition,  \* who answered an open petition: "nobody" until someone does
          talking,   \* volatile: a process drives the open reply
          aboard,    \* volatile: started Tasks a process sails
          stopped,   \* Tasks the sovereign stopped, as the ledger holds it
          told,      \* told[t]: what the conversation was told of t's end: "none" | "worked" | "stopped"
          crashes

vars == <<log, reply, offer, from, petition, talking, aboard, stopped, told, crashes>>

Entry(kind, task) == [kind |-> kind, task |-> task]
Said(l) == {i \in 1..Len(l) : l[i].kind = "said"}
Of(kind, t) == {i \in 1..Len(log) : log[i] = Entry(kind, t)}
Settled == {"answered", "failed", "stopped"}
Open == {i \in Said(log) : reply[i] = "open"}
Waiting == {i \in Said(log) : reply[i] = "none"}
Entries == 1..(MaxMessages + MaxNotYet + 2 * Cardinality(Tasks))

---------------------------------------------------------------------------
Init ==
    /\ log = <<>>
    /\ reply = [i \in Entries |-> "none"]
    /\ offer = [t \in Tasks |-> "none"]
    /\ from = [t \in Tasks |-> 0]
    /\ petition = "nobody"
    /\ talking = FALSE
    /\ aboard = {}
    /\ stopped = {}
    /\ told = [t \in Tasks |-> "none"]
    /\ crashes = 0

\* The sovereign says something, also while Theseus is still answering, also about a petition
Say ==
    /\ Cardinality(Said(log)) < MaxMessages
    /\ log' = Append(log, Entry("said", 0))
    /\ UNCHANGED <<reply, offer, from, petition, talking, aboard, stopped, told, crashes>>

\* The oldest message without a reply gets one, once the reply before it is settled
ReplyStart(i) ==
    /\ i \in Waiting /\ Open = {} /\ ~talking
    /\ \A j \in Waiting : i <= j
    /\ reply' = [reply EXCEPT ![i] = "open"]
    /\ talking' = TRUE
    /\ UNCHANGED <<log, offer, from, petition, aboard, stopped, told, crashes>>

\* After a crash the open reply goes on from its transcript; it is never begun again
ReplyResume ==
    /\ Open # {} /\ ~talking
    /\ talking' = TRUE
    /\ UNCHANGED <<log, reply, offer, from, petition, aboard, stopped, told, crashes>>

\* While answering, Theseus offers a Task
Propose(t) ==
    /\ talking /\ Open # {} /\ offer[t] = "none"
    /\ offer' = [offer EXCEPT ![t] = "offered"]
    /\ from' = [from EXCEPT ![t] = CHOOSE i \in Open : TRUE]
    /\ UNCHANGED <<log, reply, petition, talking, aboard, stopped, told, crashes>>

\* The reply's loop ended: with an answer, for want of a model or budget, or stopped by the sovereign
ReplyEnd(how) ==
    /\ talking /\ Open # {}
    /\ reply' = [i \in Entries |-> IF i \in Open THEN how ELSE reply[i]]
    /\ talking' = FALSE
    /\ UNCHANGED <<log, offer, from, petition, aboard, stopped, told, crashes>>

\* The sovereign starts an offered Task
Start(t) ==
    /\ offer[t] = "offered"
    /\ offer' = [offer EXCEPT ![t] = "started"]
    /\ log' = Append(log, Entry("started", t))
    /\ UNCHANGED <<reply, from, petition, talking, aboard, stopped, told, crashes>>

\* The sovereign orders work outright: the Task and the line that says they started it are one
\* commit. The first goal's Task is ordered so when they agree to its card (Genesis.tla CreateTask)
Order(t) ==
    /\ t \in Ordered /\ offer[t] = "none"
    /\ offer' = [offer EXCEPT ![t] = "started"]
    /\ log' = Append(log, Entry("started", t))
    /\ from' = [from EXCEPT ![t] = Len(log')]
    /\ UNCHANGED <<reply, petition, talking, aboard, stopped, told, crashes>>

\* The sovereign does not start it for now: that is written down, and the offer stays open
NotYet(t) ==
    /\ offer[t] = "offered"
    /\ Cardinality({i \in 1..Len(log) : log[i].kind = "not_yet"}) < MaxNotYet
    /\ log' = Append(log, Entry("not_yet", t))
    /\ UNCHANGED <<reply, offer, from, petition, talking, aboard, stopped, told, crashes>>

\* The sovereign stops started work that has not ended. It is written down before anything is done
\* about it, so a process that dies in between leaves it stopped
Stop(t) ==
    /\ offer[t] \in {"started", "sailing"} /\ t \notin stopped
    /\ Cardinality(stopped) < MaxStops
    /\ stopped' = stopped \cup {t}
    /\ UNCHANGED <<log, reply, offer, from, petition, talking, aboard, told, crashes>>

\* A crew takes up a started Task, or takes it up again after a crash; one that was stopped only
\* to end what it had begun
Sail(t) ==
    /\ \/ offer[t] = "started" /\ t \notin stopped
       \/ offer[t] = "sailing"
    /\ t \notin aboard
    /\ offer' = [offer EXCEPT ![t] = "sailing"]
    /\ aboard' = aboard \cup {t}
    /\ UNCHANGED <<log, reply, from, petition, talking, stopped, told, crashes>>

\* The Task's work ended, whatever its status; the conversation is told in the same commit. One
\* stopped before a crew set out ends without one
End(t) ==
    /\ \/ offer[t] = "sailing" /\ t \in aboard
       \/ offer[t] = "started" /\ t \in stopped
    /\ offer' = [offer EXCEPT ![t] = "ended"]
    /\ log' = Append(log, Entry("ended", t))
    /\ aboard' = aboard \ {t}
    /\ \E how \in (IF t \in stopped THEN {"stopped"} ELSE {})
                 \cup (IF offer[t] = "sailing" THEN {"worked"} ELSE {}) :
         told' = [told EXCEPT ![t] = how]
    /\ UNCHANGED <<reply, from, petition, talking, stopped, crashes>>

\* The sovereign answers the petition, whether or not it was talked over
AnswerPetition ==
    /\ petition = "nobody"
    /\ petition' = "sovereign"
    /\ UNCHANGED <<log, reply, offer, from, talking, aboard, stopped, told, crashes>>

\* The process dies: what is in the ledger stays
Crash ==
    /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1
    /\ talking' = FALSE /\ aboard' = {}
    /\ UNCHANGED <<log, reply, offer, from, petition, stopped, told>>

System ==
    \/ \E i \in Said(log) : ReplyStart(i)
    \/ ReplyResume
    \/ \E how \in Settled : ReplyEnd(how)
    \/ \E t \in Tasks : Sail(t) \/ End(t)

Sovereign == Say \/ AnswerPetition \/ \E t \in Tasks : Start(t) \/ Order(t) \/ NotYet(t) \/ Stop(t)

Next == System \/ Sovereign \/ Crash \/ \E t \in Tasks : Propose(t)

\* Every state may rest: nothing obliges the sovereign to speak
Talks == WF_vars((\E i \in Said(log) : ReplyStart(i)) \/ ReplyResume)
Ends == WF_vars(\E how \in Settled : ReplyEnd(how))
Works == \A t \in Tasks : WF_vars(Sail(t)) /\ WF_vars(End(t))
Spec == Init /\ [][Next]_vars /\ Talks /\ Ends /\ Works

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ \A i \in 1..Len(log) :
         /\ log[i].kind \in {"said", "started", "not_yet", "ended"}
         /\ (log[i].kind = "said") = (log[i].task = 0)
    /\ \A i \in Entries : reply[i] \in Settled \cup {"none", "open"}
    /\ \A i \in Entries : reply[i] # "none" => i \in Said(log)
    /\ \A t \in Tasks : offer[t] \in {"none", "offered", "started", "sailing", "ended"}
    /\ stopped \subseteq Tasks
    /\ told \in [Tasks -> {"none", "worked", "stopped"}]

\* One reply at a time, and a process drives one only while it is open
OneReplyAtATime == Cardinality(Open) <= 1 /\ (talking => Open # {})

\* A message is taken up only once every message before it is settled
AnsweredInOrder ==
    \A i, j \in Said(log) : (i < j /\ reply[j] # "none") => reply[i] \in Settled

\* An offer comes from a reply to a message, and ordered work from the order itself, which is the
\* line that started it (Article 2: no orphan work)
OfferIsTraced ==
    \A t \in Tasks : offer[t] # "none" =>
      \/ from[t] \in Said(log) /\ reply[from[t]] # "none"
      \/ from[t] \in Of("started", t)

\* No work the sovereign did not start, and none started twice
NoWorkUnasked ==
    \A t \in Tasks :
      Cardinality(Of("started", t)) = IF offer[t] \in {"started", "sailing", "ended"} THEN 1 ELSE 0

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

\* Talking decides nothing: only the sovereign answers a petition
TalkDecidesNothing == petition # "theseus"

Invariants == TypeOK /\ OneReplyAtATime /\ AnsweredInOrder /\ OfferIsTraced
              /\ NoWorkUnasked /\ ResultTold /\ StoppedToldAsStopped /\ TalkDecidesNothing

LogAppendOnly ==
    [][ /\ Len(log) <= Len(log')
        /\ SubSeq(log', 1, Len(log)) = log ]_vars

\* A settled reply is final
RepliesFinal == [][\A i \in Entries : reply[i] \in Settled => reply'[i] = reply[i]]_vars

\* No crew sets out on work the sovereign stopped before one did
NoSailAfterStop ==
    [][\A t \in stopped : offer[t] = "started" => offer'[t] \in {"started", "ended"}]_vars

\* No message is left without an outcome, and started work always comes back
EveryMessageSettled ==
    \A i \in Entries : (i <= Len(log) /\ log[i].kind = "said") ~> (reply[i] \in Settled)
StartedWorkComesBack == \A t \in Tasks : (offer[t] = "started") ~> (offer[t] = "ended")

=============================================================================
