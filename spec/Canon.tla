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
(* recheck at Inscribe time rejects a Proposal that conflicts: one whose   *)
(* concept no longer reads as it did when the change was made.             *)
(*                                                                         *)
(* Durability: a decision is a row in the Ledger, an inscription a commit  *)
(* in git, and no transaction spans both. So inscribing takes steps, under *)
(* a lock (the pen) that dies with its holder: write the files, commit     *)
(* them (Inscribe), then record in the Ledger how it went (Record). A      *)
(* crash may fall between any two. Whoever takes the pen next puts back    *)
(* files left without a commit (Mend), and finds a commit the Ledger has   *)
(* not heard of by the mark it carries, so no change is inscribed twice.   *)
(*                                                                         *)
(* Here TLC checks three Proposals, by crew and Captain, each inscribed in *)
(* one step (Steps = FALSE). CanonCrash.tla checks the steps and the       *)
(* crashes between them, with two Proposals by any author, and the auditor *)
(* as one more verifier. The properties are the same.                      *)
(*                                                                         *)
(* The code is stricter than Approve in one way: a Proposal recorded       *)
(* before bases were kept cannot be approved unless it creates a file,     *)
(* because nobody can tell whether it would conflict. It can be rejected.  *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Concepts,     \* concepts in the model
          Authors,      \* who writes changes: crews, the Captain, and the sovereign in their own
                        \* words (/goal), whose change the Captain approves: no author approves theirs
          Verifiers,    \* who approves and verifies: the auditor, the Captain, the sovereign
          Phil,         \* the Philosophy (identity layer) concepts among them
          Steps,        \* whether inscribing takes the steps below, or is one
          MaxProposals, \* bound on exploration
          MaxCrashes    \* bound on exploration

ASSUME Phil \subseteq Concepts /\ Authors \subseteq {"crew", "captain", "human"}
ASSUME Verifiers \subseteq {"auditor", "captain", "human"}
ASSUME Steps \in BOOLEAN

Actors    == Authors \cup Verifiers
Ops       == {"create", "update", "deprecate"}
PIds      == 1..MaxProposals

VARIABLES status,     \* [Concepts -> {"absent","draft","stable","deprecated"}]
          author,     \* author of the current content
          verifiedBy, \* verifiers valid for the current content
          rev,        \* content revision (incremented by each Inscribe)
          props,      \* [PIds -> Proposal]
          nextP,
          pen,        \* the Proposal being inscribed by whoever holds the lock; 0: nobody does
          torn,       \* the Proposal whose files are written but not committed; 0: none
          git,        \* whether a git process is at work on that commit
          told,       \* [PIds -> {"none","applied","rejected"}] what the Ledger has of the inscription
          crashes

canon == <<status, author, verifiedBy, rev>>
desk  == <<pen, torn, git, told, crashes>>
vars  == <<status, author, verifiedBy, rev, props, nextP, pen, torn, git, told, crashes>>

NoProp == [target |-> "none", op |-> "none", by |-> "none",
           state |-> "unused", approver |-> "none", base |-> <<0, {}>>]

\* What the concept's file reads like: a verification changes the text too
Text(c) == <<rev[c], verifiedBy[c]>>

\* A Proposal at its end. Nothing reads its base again, so the model forgets it: fewer states, and
\* every property still speaks of all the Proposals
Ended(p, state) == [props[p] EXCEPT !.state = state, !.base = NoProp.base]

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
    /\ pen = 0 /\ torn = 0 /\ git = FALSE /\ crashes = 0
    /\ told = [p \in PIds |-> "none"]

\* Crew, Captain or the sovereign submits a change (canon.propose), made against the concept as it
\* reads now. Canon does not change.
Propose(c, op, by) ==
    /\ nextP \in PIds
    /\ Valid(op, c)
    /\ props' = [props EXCEPT ![nextP] =
                    [target |-> c, op |-> op, by |-> by,
                     state |-> "open", approver |-> "none", base |-> Text(c)]]
    /\ nextP' = nextP + 1
    /\ UNCHANGED <<canon, desk>>

\* Approval: Philosophy only by a human (via Petition); an author cannot approve their own proposal
Approve(p, actor) ==
    /\ props[p].state = "open"
    /\ actor # props[p].by
    /\ IF props[p].target \in Phil THEN actor = "human"
                                   ELSE actor \in {"captain", "human"}
    /\ props' = [props EXCEPT ![p].state = "approved", ![p].approver = actor]
    /\ UNCHANGED <<canon, desk, nextP>>

Reject(p) ==
    /\ props[p].state = "open"
    /\ props' = [props EXCEPT ![p] = Ended(p, "rejected")]
    /\ UNCHANGED <<canon, desk, nextP>>

\* The change still applies: it is valid, and its concept reads as it did when the change was made
Fits(p) == Valid(props[p].op, props[p].target) /\ props[p].base = Text(props[p].target)

\* An approved Proposal the Ledger has no end of. One already committed counts: a crash hid it.
\* Files a crash left without their commit first go back to what git has (Mend). While a git that
\* outlived the crash is still at work its lock refuses that, and the attempt is put off.
TakePen(p) ==
    /\ pen = 0 /\ ~git
    /\ props[p].state \in {"approved", "applied"} /\ told[p] = "none"
    /\ pen' = p
    /\ torn' = 0
    /\ UNCHANGED <<canon, props, nextP, git, told, crashes>>

\* The recheck, then the files. Which files, and what they will hold, is in the Ledger first
Write(p) ==
    /\ pen = p /\ torn = 0
    /\ props[p].state = "approved" /\ Fits(p)
    /\ torn' = p /\ git' = TRUE
    /\ UNCHANGED <<canon, props, nextP, pen, told, crashes>>

\* What a commit does to the Canon and to its Proposal: the only thing that writes to Canon
Commit(p) ==
    LET c == props[p].target
        op == props[p].op IN
    /\ status' = [status EXCEPT ![c] =
                     IF op = "deprecate" THEN "deprecated" ELSE "draft"]
    /\ author' = [author EXCEPT ![c] =
                     IF op = "deprecate" THEN @ ELSE props[p].by]
    \* When content changes, earlier verification becomes history
    /\ verifiedBy' = [verifiedBy EXCEPT ![c] =
                     IF op = "deprecate" THEN @ ELSE {}]
    /\ rev' = [rev EXCEPT ![c] = @ + 1]
    /\ props' = [props EXCEPT ![p] = Ended(p, "applied")]

\* Inscribe: the commit. It needs no pen: a git started before a crash may still finish after it.
Inscribe(p) ==
    /\ torn = p /\ git
    /\ props[p].state = "approved"
    /\ Commit(p)
    /\ torn' = 0 /\ git' = FALSE
    /\ UNCHANGED <<nextP, pen, told, crashes>>

\* TakePen, Write, Inscribe and Record as one, for a model without crashes
InscribeAtOnce(p) ==
    /\ props[p].state = "approved" /\ Fits(p)
    /\ Commit(p)
    /\ told' = [told EXCEPT ![p] = "applied"]
    /\ UNCHANGED <<nextP, pen, torn, git, crashes>>

\* Conflict: the recheck fails, and the Proposal ends there
Refuse(p) ==
    /\ (Steps => pen = p) /\ torn = 0
    /\ props[p].state = "approved" /\ ~Fits(p)
    /\ props' = [props EXCEPT ![p] = Ended(p, "rejected")]
    /\ told' = [told EXCEPT ![p] = "rejected"]
    /\ pen' = 0
    /\ UNCHANGED <<canon, nextP, torn, git, crashes>>

\* The Ledger hears of the commit
Record(p) ==
    /\ pen = p /\ props[p].state = "applied"
    /\ told' = [told EXCEPT ![p] = "applied"]
    /\ pen' = 0
    /\ UNCHANGED <<canon, props, nextP, torn, git, crashes>>

\* The holder of the pen dies where it stands, with its git or without, or gives up and puts its
\* files back (a dirty work tree, a commit hook that says no). The Proposal stays approved, to be
\* tried again.
Crash ==
    /\ pen # 0 /\ crashes < MaxCrashes
    /\ pen' = 0 /\ crashes' = crashes + 1
    /\ \/ torn' = torn /\ git' \in {git, FALSE}
       \/ torn' = 0 /\ git' = FALSE
    /\ UNCHANGED <<canon, props, nextP, told>>

\* A git that outlived its holder ends without a commit, and nobody is there to put the files back
Abandon ==
    /\ pen = 0 /\ git
    /\ git' = FALSE
    /\ UNCHANGED <<canon, props, nextP, pen, torn, told, crashes>>

\* Independent verification: an author cannot verify their own content, and only committed content
\* can be verified
Verify(c, actor) ==
    /\ torn # 0 => props[torn].target # c
    /\ status[c] \in {"draft", "stable"}
    /\ actor # author[c]
    /\ actor \notin verifiedBy[c]
    /\ LET vs == verifiedBy[c] \cup {actor} IN
         /\ verifiedBy' = [verifiedBy EXCEPT ![c] = vs]
         /\ status' = [status EXCEPT ![c] =
                IF (c \in Phil /\ "human" \in vs) \/ (c \notin Phil /\ vs # {})
                  THEN "stable" ELSE @]
    /\ UNCHANGED <<author, rev, props, nextP, desk>>

Decide == \E p \in PIds : \/ \E a \in Verifiers : Approve(p, a)
                          \/ Reject(p)
Apply  == IF Steps
          THEN Abandon \/ \E p \in PIds :
                   TakePen(p) \/ Write(p) \/ Inscribe(p) \/ Refuse(p) \/ Record(p)
          ELSE \E p \in PIds : InscribeAtOnce(p) \/ Refuse(p)

Done == /\ nextP = MaxProposals + 1
        /\ \A p \in PIds : props[p].state \in {"applied", "rejected"}
        /\ \A p \in PIds : props[p].state = "applied" => told[p] = "applied"
        /\ UNCHANGED vars

Next ==
    \/ \E c \in Concepts, op \in Ops, by \in Authors : Propose(c, op, by)
    \/ Decide \/ Apply \/ Crash
    \/ \E c \in Concepts, a \in Verifiers : Verify(c, a)
    \/ Done

\* Assumption: the decision maker (Captain/human) eventually answers a Petition, and an approved
\* Proposal is eventually tried again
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

\* Article 3: whatever crashes, a Proposal is inscribed at most once: every revision of a concept is
\* one applied Proposal
InscribedOnce ==
    \A c \in Concepts :
        rev[c] = Cardinality({p \in PIds : props[p].target = c /\ props[p].state = "applied"})

\* Files are only ever written for a change that still fits, so finishing their commit is safe
TornFits == /\ git => torn # 0
            /\ torn # 0 => props[torn].state = "approved" /\ Fits(torn)

\* Article 5: the Ledger says of an inscription only what happened
ToldTruly == \A p \in PIds : told[p] # "none" => props[p].state = told[p]

Invariants == TypeOK /\ StableIsIndependentlyVerified /\ SovereignPhilosophy
              /\ HumanApprovesPhilosophy /\ NoSelfApproval
              /\ InscribedOnce /\ TornFits /\ ToldTruly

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

\* A change lands only on the text it was made against, so it never undoes one nobody showed its author
NoLostUpdate ==
    [][\A p \in PIds : (props[p].state # "applied" /\ props'[p].state = "applied")
          => props[p].base = Text(props[p].target)]_vars

\* A decision is final, and so is how it ended
DecidedOnce ==
    [][\A p \in PIds : /\ props[p].state \in {"applied", "rejected"} => props'[p] = props[p]
                       /\ props[p].approver # "none" => props'[p].approver = props[p].approver
                       /\ told[p] # "none" => told'[p] = told[p]]_vars

\* Every approval ends in the Ledger, as inscribed or as refused
EveryApprovalTold ==
    \A p \in PIds : (props[p].state = "approved") ~> (told[p] # "none")

\* Every Proposal is eventually resolved (applied or rejected)
EveryProposalResolved ==
    \A p \in PIds : (props[p].state = "open") ~> (props[p].state \in {"applied", "rejected"})

=============================================================================
