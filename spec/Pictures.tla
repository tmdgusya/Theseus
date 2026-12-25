------------------------------ MODULE Pictures ------------------------------
(***************************************************************************)
(* Pictures that go with a message (Conversation.tla).                     *)
(*                                                                         *)
(* A picture leaves the machine, so what leaves has to be what the         *)
(* sovereign put there and saw. This module specifies:                     *)
(*  - a picture is read once, when the sovereign attaches it. The file may *)
(*    change afterwards, by a crew for one; the message keeps what they    *)
(*    saw (Article 1)                                                      *)
(*  - the message and its pictures reach the ledger in one commit, before  *)
(*    anything is sent. Every request, a retry on another model and one    *)
(*    after a crash too, carries those same bytes (Article 3)              *)
(*  - a message with a picture goes only to models that see pictures. When *)
(*    the model in use sees none, the sovereign chooses another, or to     *)
(*    send the words alone (Article 5)                                     *)
(*  - a later message sends the earlier picture again, or says that it is  *)
(*    left out: it is never dropped without a word (Article 5)             *)
(*                                                                         *)
(* Message 1 may carry a picture; message 2 is words alone, answered with  *)
(* message 1 in its history.                                               *)
(***************************************************************************)
EXTENDS Naturals, Sequences

CONSTANTS
    Contents,    \* what a picture file may hold
    Models,      \* every model that is connected
    Seeing,      \* those that see pictures
    MaxCrashes

ASSUME Seeing \subseteq Models

None == "none"
Messages == {1, 2}

\* The role's models, in the order they are tried
Chains == {<<m>> : m \in Models} \cup {<<m, n>> : m, n \in Models}

VARIABLES
    chain,     \* the role's models. It does not change here
    disk,      \* what the file holds now
    box,       \* volatile: the picture beside the words being typed
    seen,      \* history: what the sovereign attached, as its tag in the box shows it
    kept,      \* ledger: the picture of message 1
    said,      \* ledger: how many messages were said
    line,      \* ledger: the models left to try for the open answer
    at,        \* ledger: "idle" | "open" | "ended"; of message `said`
    sent,      \* every request that went out: [msg, to, pic, told]
    agreed,    \* history: the picture the sovereign saw when they sent message 1
    crashes

vars == <<chain, disk, box, seen, kept, said, line, at, sent, agreed, crashes>>

Sees(m) == m \in Seeing
SeeingOf(models) == SelectSeq(models, Sees)

Init ==
    /\ chain \in Chains
    /\ disk \in Contents /\ box = None /\ seen = None /\ kept = None /\ said = 0
    /\ line = <<>> /\ at = "idle" /\ sent = {} /\ agreed = None /\ crashes = 0

\* Whoever writes files, a crew or another program, writes this one
FileChanges ==
    /\ disk' \in Contents \ {disk}
    /\ UNCHANGED <<chain, box, seen, kept, said, line, at, sent, agreed, crashes>>

\* The sovereign drops the file on the box, pastes it, or names it and sees its tag
Attach ==
    /\ said = 0
    /\ box' = disk /\ seen' = disk
    /\ UNCHANGED <<chain, disk, kept, said, line, at, sent, agreed, crashes>>

Remove ==
    /\ box # None
    /\ box' = None /\ seen' = None
    /\ UNCHANGED <<chain, disk, kept, said, line, at, sent, agreed, crashes>>

\* Message 1 goes out with what is in the box, to those of `models` that see it
SayTo(models) ==
    /\ said = 0
    /\ kept' = box /\ agreed' = seen
    /\ line' = IF box = None THEN models ELSE SeeingOf(models)
    /\ said' = 1 /\ at' = "open" /\ box' = None /\ seen' = None
    /\ UNCHANGED <<chain, disk, sent, crashes>>

\* The model in use sees pictures, or there is none to see
Say == (box = None \/ Sees(Head(chain))) /\ SayTo(chain)

\* It does not: the sovereign picks another one that does, for this message
SayToAnother(m) == box # None /\ ~Sees(Head(chain)) /\ Sees(m) /\ SayTo(<<m>>)

\* Words alone are sent by taking the picture out first (Remove, then Say)

SayAgain ==
    /\ said = 1 /\ at = "ended"
    /\ said' = 2 /\ at' = "open" /\ line' = chain
    /\ UNCHANGED <<chain, disk, box, seen, kept, sent, agreed, crashes>>

\* One request. The picture comes from the ledger. A model that sees none is told that there was
\* one, and so is the sovereign
Request ==
    /\ at = "open" /\ line # <<>>
    /\ LET m == Head(line)
           shown == kept # None /\ Sees(m)
       IN sent' = sent \cup {[msg |-> said, to |-> m,
                              pic |-> IF shown THEN kept ELSE None,
                              told |-> kept # None /\ ~shown]}
    /\ UNCHANGED <<chain, disk, box, seen, kept, said, line, at, agreed, crashes>>

Asked == at = "open" /\ line # <<>> /\ \E r \in sent : r.msg = said /\ r.to = Head(line)

Answer ==
    /\ Asked
    /\ at' = "ended"
    /\ UNCHANGED <<chain, disk, box, seen, kept, said, line, sent, agreed, crashes>>

\* The provider failed: the next model is tried, and with none left the failure is told
Fail ==
    /\ Asked
    /\ line' = Tail(line)
    /\ at' = IF Tail(line) = <<>> THEN "ended" ELSE "open"
    /\ UNCHANGED <<chain, disk, box, seen, kept, said, sent, agreed, crashes>>

\* The box is lost with the process. An open answer goes on from the ledger
Crash ==
    /\ crashes < MaxCrashes
    /\ crashes' = crashes + 1
    /\ box' = None /\ seen' = None
    /\ UNCHANGED <<chain, disk, kept, said, line, at, sent, agreed>>

System == Request \/ Answer \/ Fail
Next ==
    \/ FileChanges \/ Attach \/ Remove \/ Say \/ SayAgain \/ System \/ Crash
    \/ \E m \in Models : SayToAnother(m)

Spec == Init /\ [][Next]_vars /\ WF_vars(Request) /\ WF_vars(Answer \/ Fail)

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ chain \in Chains
    /\ disk \in Contents /\ {box, seen, kept, agreed} \subseteq Contents \cup {None}
    /\ said \in {0} \cup Messages /\ at \in {"idle", "open", "ended"}
    /\ line \in Seq(Models) /\ crashes \in 0..MaxCrashes
    /\ sent \subseteq [msg : Messages, to : Models, pic : Contents \cup {None}, told : BOOLEAN]

\* Article 1: whatever leaves is what the sovereign put into the message and saw, in every request
OnlyWhatWasAttached == \A r \in sent : r.pic \in {agreed, None}

\* Article 5: a picture that a request leaves out is spoken of
NeverDroppedSilently == \A r \in sent : agreed # None => r.pic = agreed \/ r.told

\* The message the picture came with never goes without it
CarriedByItsMessage == \A r \in sent : r.msg = 1 => r.pic = agreed

\* A model that sees none is sent none
OnlyToSeeing == \A r \in sent : r.pic # None => Sees(r.to)

\* Article 4: the ledger had it before it left
KeptBeforeSent == \A r \in sent : r.pic # None => kept = r.pic

Invariants == /\ TypeOK /\ OnlyWhatWasAttached /\ NeverDroppedSilently
              /\ CarriedByItsMessage /\ OnlyToSeeing /\ KeptBeforeSent

\* Article 3: what a message carries is never changed
KeptForGood == [][said > 0 => kept' = kept]_vars

\* A message with a picture always has a model to go to, and is settled
AlwaysSettled == []<>(at # "open")

=============================================================================
