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
(*  - work goes on after a crash without being asked for again, until the  *)
(*    sovereign stops it; stopped work never sails again (Article 1)       *)
(*  - how started work ended comes back into the conversation, in the same *)
(*    commit that ends it (Article 5)                                      *)
(*  - talking about a petition leaves it open; only the sovereign answers  *)
(*    it (Article 1)                                                       *)
(*                                                                         *)
(* A reply's own steps (turns, scripts, retries down a model chain) are    *)
(* AgentLoop's, Journal's and Dispatch's; here a reply is open or settled. *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxMessages,  \* messages the sovereign says
          Tasks,        \* Tasks Theseus may offer
          MaxNotYet,    \* "not yet" answers, to keep the log finite
          MaxCrashes

VARIABLES log,       \* append-only: what was said and what became of offers
          reply,     \* reply[i], for a "said" entry i of the log
          offer,     \* offer[t]: "none" | "offered" | "started" | "sailing" | "ended"
          stopped,   \* started Tasks the sovereign stopped
          from,      \* from[t]: the message whose reply offered t, 0 before
          petition,  \* who answered an open petition: "nobody" until someone does
          talking,   \* volatile: a process drives the open reply
          aboard,    \* volatile: started Tasks a process sails
          crashes

vars == <<log, reply, offer, stopped, from, petition, talking, aboard, crashes>>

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
    /\ stopped = {}
    /\ from = [t \in Tasks |-> 0]
    /\ petition = "nobody"
    /\ talking = FALSE
    /\ aboard = {}
    /\ crashes = 0

\* The sovereign says something, also while Theseus is still answering, also about a petition
Say ==
    /\ Cardinality(Said(log)) < MaxMessages
    /\ log' = Append(log, Entry("said", 0))
    /\ UNCHANGED <<reply, offer, stopped, from, petition, talking, aboard, crashes>>

\* The oldest message without a reply gets one, once the reply before it is settled
ReplyStart(i) ==
    /\ i \in Waiting /\ Open = {} /\ ~talking
    /\ \A j \in Waiting : i <= j
    /\ reply' = [reply EXCEPT ![i] = "open"]
    /\ talking' = TRUE
    /\ UNCHANGED <<log, offer, stopped, from, petition, aboard, crashes>>

\* After a crash the open reply goes on from its transcript; it is never begun again
ReplyResume ==
    /\ Open # {} /\ ~talking
    /\ talking' = TRUE
    /\ UNCHANGED <<log, reply, offer, stopped, from, petition, aboard, crashes>>

\* While answering, Theseus offers a Task
Propose(t) ==
    /\ talking /\ Open # {} /\ offer[t] = "none"
    /\ offer' = [offer EXCEPT ![t] = "offered"]
    /\ from' = [from EXCEPT ![t] = CHOOSE i \in Open : TRUE]
    /\ UNCHANGED <<log, reply, stopped, petition, talking, aboard, crashes>>

\* The reply's loop ended: with an answer, for want of a model or budget, or stopped by the sovereign
ReplyEnd(how) ==
    /\ talking /\ Open # {}
    /\ reply' = [i \in Entries |-> IF i \in Open THEN how ELSE reply[i]]
    /\ talking' = FALSE
    /\ UNCHANGED <<log, offer, stopped, from, petition, aboard, crashes>>

\* The sovereign starts an offered Task
Start(t) ==
    /\ offer[t] = "offered"
    /\ offer' = [offer EXCEPT ![t] = "started"]
    /\ log' = Append(log, Entry("started", t))
    /\ UNCHANGED <<reply, stopped, from, petition, talking, aboard, crashes>>

\* The sovereign does not start it for now: that is written down, and the offer stays open
NotYet(t) ==
    /\ offer[t] = "offered"
    /\ Cardinality({i \in 1..Len(log) : log[i].kind = "not_yet"}) < MaxNotYet
    /\ log' = Append(log, Entry("not_yet", t))
    /\ UNCHANGED <<reply, offer, stopped, from, petition, talking, aboard, crashes>>

\* A crew takes up a started Task, or takes it up again after a crash: nobody has to ask twice
Sail(t) ==
    /\ offer[t] \in {"started", "sailing"} /\ t \notin aboard /\ t \notin stopped
    /\ offer' = [offer EXCEPT ![t] = "sailing"]
    /\ aboard' = aboard \cup {t}
    /\ UNCHANGED <<log, reply, stopped, from, petition, talking, crashes>>

\* The sovereign stops started work, whether or not a crew is at it now. It is written down
\* first; a crew at sea hears of it and comes back
Stop(t) ==
    /\ offer[t] \in {"started", "sailing"} /\ t \notin stopped
    /\ stopped' = stopped \cup {t}
    /\ UNCHANGED <<log, reply, offer, from, petition, talking, aboard, crashes>>

\* The Task's work ended, whatever its status; the conversation is told in the same commit.
\* Stopped work ends without a crew too: none will take it up again
End(t) ==
    /\ offer[t] \in {"started", "sailing"}
    /\ t \in aboard \/ t \in stopped
    /\ offer' = [offer EXCEPT ![t] = "ended"]
    /\ log' = Append(log, Entry("ended", t))
    /\ aboard' = aboard \ {t}
    /\ UNCHANGED <<reply, stopped, from, petition, talking, crashes>>

\* The sovereign answers the petition, whether or not it was talked over
AnswerPetition ==
    /\ petition = "nobody"
    /\ petition' = "sovereign"
    /\ UNCHANGED <<log, reply, offer, stopped, from, talking, aboard, crashes>>

\* The process dies: what is in the ledger stays
Crash ==
    /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1
    /\ talking' = FALSE /\ aboard' = {}
    /\ UNCHANGED <<log, reply, offer, stopped, from, petition>>

System ==
    \/ \E i \in Said(log) : ReplyStart(i)
    \/ ReplyResume
    \/ \E how \in Settled : ReplyEnd(how)
    \/ \E t \in Tasks : Sail(t) \/ End(t)

Sovereign == Say \/ AnswerPetition \/ \E t \in Tasks : Start(t) \/ NotYet(t) \/ Stop(t)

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
    /\ \A t \in stopped : offer[t] \in {"started", "sailing", "ended"}

\* One reply at a time, and a process drives one only while it is open
OneReplyAtATime == Cardinality(Open) <= 1 /\ (talking => Open # {})

\* A message is taken up only once every message before it is settled
AnsweredInOrder ==
    \A i, j \in Said(log) : (i < j /\ reply[j] # "none") => reply[i] \in Settled

\* An offer comes from a reply to a message (Article 2: no orphan work)
OfferIsTraced ==
    \A t \in Tasks : offer[t] # "none" => from[t] \in Said(log) /\ reply[from[t]] # "none"

\* No work the sovereign did not start, and none started twice
NoWorkUnasked ==
    \A t \in Tasks :
      Cardinality(Of("started", t)) = IF offer[t] \in {"started", "sailing", "ended"} THEN 1 ELSE 0

\* Ended work is in the conversation, once, after its start
ResultTold ==
    \A t \in Tasks :
      /\ Cardinality(Of("ended", t)) = IF offer[t] = "ended" THEN 1 ELSE 0
      /\ \A i \in Of("ended", t) : \E j \in Of("started", t) : j < i

\* Talking decides nothing: only the sovereign answers a petition
TalkDecidesNothing == petition # "theseus"

Invariants == TypeOK /\ OneReplyAtATime /\ AnsweredInOrder /\ OfferIsTraced
              /\ NoWorkUnasked /\ ResultTold /\ TalkDecidesNothing

LogAppendOnly ==
    [][ /\ Len(log) <= Len(log')
        /\ SubSeq(log', 1, Len(log)) = log ]_vars

\* A stop is final, and no crew takes stopped work up, also after a crash (Article 1)
StoppedStaysAshore ==
    [][ /\ stopped \subseteq stopped'
        /\ \A t \in stopped : t \in aboard' => t \in aboard ]_vars

\* Stopping one Task leaves the others at sea: a crew comes back only when its own work ended
\* or the process died
OneStopStopsOne ==
    [][\A t \in aboard : t \notin aboard' => offer'[t] = "ended" \/ crashes' # crashes]_vars

\* A settled reply is final
RepliesFinal == [][\A i \in Entries : reply[i] \in Settled => reply'[i] = reply[i]]_vars

\* No message is left without an outcome, and started work always comes back
EveryMessageSettled ==
    \A i \in Entries : (i <= Len(log) /\ log[i].kind = "said") ~> (reply[i] \in Settled)
StartedWorkComesBack == \A t \in Tasks : (offer[t] = "started") ~> (offer[t] = "ended")

=============================================================================
