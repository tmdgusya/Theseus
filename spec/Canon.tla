------------------------------- MODULE Canon -------------------------------
(***************************************************************************)
(* Canon governance: formalizes Charter Articles 1, 3, 4.                  *)
(*                                                                         *)
(*  Article 1, Sovereignty — a Philosophy concept cannot become stable     *)
(*    without human verification, and only a human can approve a           *)
(*    Philosophy Proposal                                                  *)
(*  Article 3, plank — concepts are never deleted. deprecated cannot be    *)
(*    undone. Canon changes only by Inscribe of an approved Proposal       *)
(*  Article 4, provenance — stable requires independent verification (a    *)
(*    verifier who is not the author). When content changes, earlier       *)
(*    verification becomes invalid (OKF verified rule)                     *)
(*                                                                         *)
(* Concurrency: several Crews may propose changes to the same concept. A   *)
(* recheck at Inscribe time rejects a Proposal that conflicts.             *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Concepts,     \* concepts in the model
          Phil,         \* the Philosophy (identity layer) concepts among them
          MaxProposals  \* bound on exploration

ASSUME Phil \subseteq Concepts

Authors   == {"crew", "captain"}
Verifiers == {"auditor", "captain", "human"}
Actors    == Authors \cup Verifiers
Ops       == {"create", "update", "deprecate"}
PIds      == 1..MaxProposals

VARIABLES status,     \* [Concepts -> {"absent","draft","stable","deprecated"}]
          author,     \* author of the current content
          verifiedBy, \* verifiers valid for the current content
          rev,        \* content revision (incremented by each Inscribe)
          props,      \* [PIds -> Proposal]
          nextP

vars == <<status, author, verifiedBy, rev, props, nextP>>

NoProp == [target |-> "none", op |-> "none", by |-> "none",
           state |-> "unused", approver |-> "none"]

Valid(op, c) ==
    CASE op = "create"    -> status[c] = "absent"
      [] op = "update"    -> status[c] \in {"draft", "stable"}
      [] op = "deprecate" -> status[c] \in {"draft", "stable"}

---------------------------------------------------------------------------
Init ==
    /\ status = [c \in Concepts |-> "absent"]
    /\ author = [c \in Concepts |-> "none"]
    /\ verifiedBy = [c \in Concepts |-> {}]
    /\ rev = [c \in Concepts |-> 0]
    /\ props = [p \in PIds |-> NoProp]
    /\ nextP = 1

\* Crew or Captain submits a change (canon.propose). Canon does not change.
Propose(c, op, by) ==
    /\ nextP \in PIds
    /\ Valid(op, c)
    /\ props' = [props EXCEPT ![nextP] =
                    [target |-> c, op |-> op, by |-> by,
                     state |-> "open", approver |-> "none"]]
    /\ nextP' = nextP + 1
    /\ UNCHANGED <<status, author, verifiedBy, rev>>

\* Approval: Philosophy only by a human (via Petition); an author cannot approve their own proposal
Approve(p, actor) ==
    /\ props[p].state = "open"
    /\ actor # props[p].by
    /\ IF props[p].target \in Phil THEN actor = "human"
                                   ELSE actor \in {"captain", "human"}
    /\ props' = [props EXCEPT ![p].state = "approved", ![p].approver = actor]
    /\ UNCHANGED <<status, author, verifiedBy, rev, nextP>>

Reject(p) ==
    /\ props[p].state = "open"
    /\ props' = [props EXCEPT ![p].state = "rejected"]
    /\ UNCHANGED <<status, author, verifiedBy, rev, nextP>>

\* Inscribe: the only path that writes to Canon. A recheck at that moment blocks concurrent conflicts.
Inscribe(p) ==
    LET c == props[p].target
        op == props[p].op IN
    /\ props[p].state = "approved"
    /\ IF Valid(op, c)
         THEN /\ status' = [status EXCEPT ![c] =
                               IF op = "deprecate" THEN "deprecated" ELSE "draft"]
              /\ author' = [author EXCEPT ![c] =
                               IF op = "deprecate" THEN @ ELSE props[p].by]
              \* When content changes, earlier verification becomes history
              /\ verifiedBy' = [verifiedBy EXCEPT ![c] =
                               IF op = "deprecate" THEN @ ELSE {}]
              /\ rev' = [rev EXCEPT ![c] = @ + 1]
              /\ props' = [props EXCEPT ![p].state = "applied"]
         ELSE /\ props' = [props EXCEPT ![p].state = "rejected"]  \* conflict
              /\ UNCHANGED <<status, author, verifiedBy, rev>>
    /\ UNCHANGED nextP

\* Independent verification: an author cannot verify their own content
Verify(c, actor) ==
    /\ status[c] \in {"draft", "stable"}
    /\ actor # author[c]
    /\ actor \notin verifiedBy[c]
    /\ LET vs == verifiedBy[c] \cup {actor} IN
         /\ verifiedBy' = [verifiedBy EXCEPT ![c] = vs]
         /\ status' = [status EXCEPT ![c] =
                IF (c \in Phil /\ "human" \in vs) \/ (c \notin Phil /\ vs # {})
                  THEN "stable" ELSE @]
    /\ UNCHANGED <<author, rev, props, nextP>>

Decide == \E p \in PIds : \/ \E a \in Verifiers : Approve(p, a)
                          \/ Reject(p)
Apply  == \E p \in PIds : Inscribe(p)

Done == /\ nextP = MaxProposals + 1
        /\ \A p \in PIds : props[p].state \in {"applied", "rejected"}
        /\ UNCHANGED vars

Next ==
    \/ \E c \in Concepts, op \in Ops, by \in Authors : Propose(c, op, by)
    \/ Decide \/ Apply
    \/ \E c \in Concepts, a \in Verifiers : Verify(c, a)
    \/ Done

\* Assumption: the decision maker (Captain/human) eventually answers a Petition
Spec == Init /\ [][Next]_vars /\ WF_vars(Decide) /\ WF_vars(Apply)

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ status \in [Concepts -> {"absent", "draft", "stable", "deprecated"}]
    /\ \A c \in Concepts : verifiedBy[c] \subseteq Verifiers

\* Article 4: stable has a currently valid verification by someone other than the author
StableIsIndependentlyVerified ==
    \A c \in Concepts : status[c] = "stable" =>
        /\ verifiedBy[c] # {}
        /\ author[c] \notin verifiedBy[c]

\* Article 1: if a Philosophy concept is stable, a human verified it
SovereignPhilosophy ==
    \A c \in Phil : status[c] = "stable" => "human" \in verifiedBy[c]

\* Article 1: only a human approves a Philosophy Proposal
HumanApprovesPhilosophy ==
    \A p \in PIds : (props[p].target \in Phil /\ props[p].state \in {"approved", "applied"})
                       => props[p].approver = "human"

\* No self-approval
NoSelfApproval ==
    \A p \in PIds : props[p].approver # "none" => props[p].approver # props[p].by

Invariants == TypeOK /\ StableIsIndependentlyVerified /\ SovereignPhilosophy
              /\ HumanApprovesPhilosophy /\ NoSelfApproval

\* Article 3: no deletion
NoDeletion ==
    [][\A c \in Concepts : status[c] # "absent" => status'[c] # "absent"]_vars

\* Article 3: deprecated cannot be undone (replaced only through superseded_by)
DeprecationIsFinal ==
    [][\A c \in Concepts : status[c] = "deprecated" => status'[c] = "deprecated"]_vars

\* Article 3: content changes only by Inscribe — whenever the revision changes, some Proposal became applied in that same step
OnlyInscribeWrites ==
    [][\A c \in Concepts : rev'[c] # rev[c] =>
          \E p \in PIds : /\ props[p].state = "approved"
                          /\ props'[p].state = "applied"
                          /\ props[p].target = c]_vars

\* Every Proposal is eventually resolved (applied or rejected)
EveryProposalResolved ==
    \A p \in PIds : (props[p].state = "open") ~> (props[p].state \in {"applied", "rejected"})

=============================================================================
