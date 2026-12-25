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
(* One pick: what the sovereign wants (Philosophy, the World, a Goal) is   *)
(* true because they want it, so their approval of it also verifies it. It *)
(* vouches for what they were shown and nothing else. Where nothing can    *)
(* change the content on its way into git, one commit has both. Where a    *)
(* commit hook could, the verification waits until the content is seen in  *)
(* git, and is a second commit (Vouch) before the Ledger is told: content  *)
(* that the hook made different stays draft (VerifiedAsShown). What is     *)
(* only claimed to be so, such as an Observation, their approval lets in   *)
(* and does not verify.                                                    *)
(*                                                                         *)
(* Rules: how work is done from now on (a Way) is the sovereign's as the   *)
(* Philosophy is, and they make one with a single pick. Theseus writes     *)
(* down what they said, so nobody else can even propose one: no crew, no   *)
(* dream, and no mode that works without asking (OnlyAPickMakesAWay).      *)
(* Their pick is on record before anything follows from it, so a crash     *)
(* right after it loses nothing (NoPickLost).                              *)
(*                                                                         *)
(* By the record: a page is a file, and whoever has a shell can write any  *)
(* words there, a signature and a commit like ours included (Behind). So   *)
(* what work is held to is read from the Ledger, never from the page       *)
(* (HeldTo): a page written behind Theseus's back makes no rule and undoes *)
(* none. The sovereign is told that it reads otherwise, and may have it    *)
(* put back (PutBack) or pick its words, which is a change like any other. *)
(*                                                                         *)
(* The owner writes on those pages too, and may not have committed it. So  *)
(* text that git does not have (loose) is never written over nor taken     *)
(* away: before Theseus writes that page it is committed as it was found,  *)
(* by itself and in nobody's name (KeepFound), or the change waits until   *)
(* the owner did that (NothingUncommittedLost).                            *)
(* The variables of the Canon speak of what Theseus wrote.                 *)
(*                                                                         *)
(* Here TLC checks three Proposals, by crew and Captain, each inscribed in *)
(* one step (Steps = FALSE). CanonCrash.tla checks the steps and the       *)
(* crashes between them, with two Proposals by any author, and the auditor *)
(* as one more verifier. CanonRules.tla checks one rule through three      *)
(* picks, while anybody writes on its page. The properties are the same.   *)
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
          Ways,         \* the rules they keep for how work is done
          Wants,        \* the concepts that say what the sovereign wants, both of these among them
          Strangers,    \* those whose pages somebody writes behind Theseus's back here: it could be
                        \* any of them, and each doubles the states
          Steps,        \* whether inscribing takes the steps below, or is one
          Hooks,        \* whether the repository has a commit hook, or may have: {TRUE}, {FALSE} or both
          MaxProposals, \* bound on exploration
          MaxCrashes    \* bound on exploration

ASSUME Phil \cup Ways \subseteq Wants /\ Wants \cup Strangers \subseteq Concepts
ASSUME Authors \subseteq {"crew", "captain", "human"}
ASSUME Verifiers \subseteq {"auditor", "captain", "human"}
ASSUME Steps \in BOOLEAN /\ Hooks \subseteq BOOLEAN

Actors    == Authors \cup Verifiers
HumanOnly == Phil \cup Ways
Ops       == {"create", "update", "deprecate"}
PIds      == 1..MaxProposals

VARIABLES status,     \* [Concepts -> {"absent","draft","stable","deprecated"}]
          author,     \* author of the current content
          verifiedBy, \* verifiers valid for the current content
          rev,        \* content revision (incremented by each Inscribe)
          reads,      \* [Concepts -> 0..MaxProposals]: the Proposal whose text, as it was shown to
                      \* its approver, is the current content; 0: a commit hook changed it
          page,       \* [Concepts -> {"ours", "theirs"}]: whether the file reads as Theseus wrote it
          loose,      \* [Concepts -> BOOLEAN]: whether git does not have what the file reads
          place,      \* [PIds -> 0..MaxProposals]: which change to its concept it was, by the order in
                      \* which the Ledger says that they were begun; 0: it is not in git
          picked,     \* [Ways -> {"none"} \cup Ops]: what they picked, and nobody has proposed yet
          props,      \* [PIds -> Proposal]
          nextP,
          pen,        \* the Proposal being inscribed by whoever holds the lock; 0: nobody does
          torn,       \* the Proposal for which files are written but not committed; 0: none
          git,        \* whether a git process is at work on that commit
          told,       \* [PIds -> {"none","applied","rejected"}] what the Ledger has of the inscription
          crashes,
          hooked      \* whether something may change the content on its way into git

canon == <<status, author, verifiedBy, rev, reads, page, loose, place>>
desk  == <<pen, torn, git, told, crashes, hooked>>
vars  == <<status, author, verifiedBy, rev, reads, page, loose, place, picked, props, nextP, pen, torn, git,
           told, crashes, hooked>>

NoProp == [target |-> "none", op |-> "none", by |-> "none",
           state |-> "unused", approver |-> "none", base |-> <<0, {}, "ours">>]

\* What the concept's file reads like: a verification changes the text too, and so does a stranger
Text(c) == <<rev[c], verifiedBy[c], page[c]>>

\* A Proposal at its end. Nothing reads its base again, so the model forgets it: fewer states, and
\* every property still speaks of all the Proposals
Ended(p, state) == [props[p] EXCEPT !.state = state, !.base = NoProp.base]

Valid(op, c) ==
    CASE op = "create"    -> status[c] = "absent"
      [] op = "update"    -> status[c] \in {"draft", "stable"}
      [] op = "deprecate" -> status[c] \in {"draft", "stable"}

\* The words on the page: of a Proposal, or somebody's own
Forged  == MaxProposals + 1
Said(c) == IF page[c] = "ours" THEN reads[c] ELSE Forged

\* What work is held to: the Proposal whose words these are, 0 when there is no rule. By the Ledger:
\* the last change to it that is known as applied, if a human decided it and it did not drop the rule.
\* The last by its place, not by when the Ledger heard of it: a crash may delay that. Said(c) has no
\* part in it.
HeldTo(c) ==
    LET known == {p \in PIds : props[p].target = c /\ told[p] = "applied"} IN
    IF c \notin Ways \/ known = {} THEN 0
    ELSE LET p == CHOOSE p \in known : \A q \in known : place[q] <= place[p] IN
         IF props[p].approver = "human" /\ props[p].op # "deprecate" THEN p ELSE 0

\* A place for one more Proposal, beside those that a pick waits for
Room == nextP + Cardinality({c \in Ways : picked[c] # "none"}) \in PIds

---------------------------------------------------------------------------
Init ==
    /\ hooked \in Hooks
    /\ status = [c \in Concepts |-> "absent"]
    /\ author = [c \in Concepts |-> "none"]
    /\ verifiedBy = [c \in Concepts |-> {}]
    /\ rev = [c \in Concepts |-> 0]
    /\ reads = [c \in Concepts |-> 0]
    /\ page = [c \in Concepts |-> "ours"]
    /\ loose = [c \in Concepts |-> FALSE]
    /\ place = [p \in PIds |-> 0]
    /\ picked = [c \in Ways |-> "none"]
    /\ props = [p \in PIds |-> NoProp]
    /\ nextP = 1
    /\ pen = 0 /\ torn = 0 /\ git = FALSE /\ crashes = 0
    /\ told = [p \in PIds |-> "none"]

\* Any crew, or anybody else, writes any words on a page, signed and committed as they like or not
\* committed, at any time. (While Theseus writes that page itself, this is what a commit hook does to it: Commit.)
Behind(c) ==
    /\ torn # 0 => props[torn].target # c
    /\ page[c] = "ours"
    /\ page' = [page EXCEPT ![c] = "theirs"]
    /\ loose' \in {loose, [loose EXCEPT ![c] = TRUE]}
    /\ UNCHANGED <<status, author, verifiedBy, rev, reads, place, picked, props, nextP, desk>>

\* What somebody wrote on a page goes into git as it is: whoever wrote it commits it, or Theseus does
\* before it writes there at the sovereign's pick. That approves nothing and vouches for nothing
KeepFound(c) ==
    /\ loose[c]
    /\ loose' = [loose EXCEPT ![c] = FALSE]
    /\ UNCHANGED <<status, author, verifiedBy, rev, reads, page, place, picked, props, nextP, desk>>

\* The page of a rule reads again as they decided it, at their pick. It decides nothing. Not while a
\* change to it is in git and the Ledger has not heard
PutBack(c) ==
    /\ pen = 0 /\ torn = 0
    /\ page[c] = "theirs" /\ ~loose[c] /\ HeldTo(c) # 0
    /\ \A p \in PIds : props[p].target = c /\ props[p].state = "applied" => told[p] = "applied"
    /\ page' = [page EXCEPT ![c] = "ours"]
    /\ reads' = [reads EXCEPT ![c] = HeldTo(c)]
    /\ verifiedBy' = [verifiedBy EXCEPT ![c] = {"human"}]
    /\ status' = [status EXCEPT ![c] = "stable"]
    /\ UNCHANGED <<author, rev, loose, place, picked, props, nextP, desk>>

\* The sovereign picks a rule on a card, or that one is dropped. That goes on record first
Pick(c, op) ==
    /\ picked[c] = "none" /\ Room /\ Valid(op, c)
    /\ picked' = [picked EXCEPT ![c] = op]
    /\ UNCHANGED <<canon, props, nextP, desk>>

\* Meanwhile it makes no sense any more, and they are told
Moot(c) ==
    /\ picked[c] # "none" /\ ~Valid(picked[c], c)
    /\ picked' = [picked EXCEPT ![c] = "none"]
    /\ UNCHANGED <<canon, props, nextP, desk>>

\* Crew, Captain or the sovereign submits a change (canon.propose), made against the concept as it
\* reads now. Canon does not change. A change to a rule is written down by Theseus, from a pick
Propose(c, op, by) ==
    /\ nextP \in PIds
    /\ Valid(op, c)
    /\ IF c \in Ways THEN by = "captain" /\ picked[c] = op ELSE Room
    /\ picked' = IF c \in Ways THEN [picked EXCEPT ![c] = "none"] ELSE picked
    /\ props' = [props EXCEPT ![nextP] =
                    [target |-> c, op |-> op, by |-> by,
                     state |-> "open", approver |-> "none", base |-> Text(c)]]
    /\ nextP' = nextP + 1
    /\ UNCHANGED <<canon, desk>>

\* Approval, on the change as it reads: nothing asks the sovereign about it before. Philosophy and
\* rules only by a human; an author cannot approve their own proposal
Approve(p, actor) ==
    /\ props[p].state = "open"
    /\ actor # props[p].by
    /\ IF props[p].target \in HumanOnly THEN actor = "human"
                                        ELSE actor \in {"captain", "human"}
    /\ props' = [props EXCEPT ![p].state = "approved", ![p].approver = actor]
    /\ UNCHANGED <<canon, desk, picked, nextP>>

Reject(p) ==
    /\ props[p].state = "open"
    /\ props' = [props EXCEPT ![p] = Ended(p, "rejected")]
    /\ UNCHANGED <<canon, desk, picked, nextP>>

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
    /\ UNCHANGED <<canon, picked, props, nextP, git, told, crashes, hooked>>

\* The recheck, then the files. Which files, and what they will hold, is in the Ledger first. A page
\* with text that git does not have is not written over: the change waits
Write(p) ==
    /\ pen = p /\ torn = 0 /\ ~loose[props[p].target]
    /\ props[p].state = "approved" /\ Fits(p)
    /\ torn' = p /\ git' = TRUE
    /\ UNCHANGED <<canon, picked, props, nextP, pen, told, crashes, hooked>>

\* The sovereign's approval of p is to verify it too, and has not yet: they want it, somebody else
\* wrote it, and it still reads as they were shown
Due(p) == LET c == props[p].target IN
    /\ props[p].state = "applied" /\ props[p].approver = "human"
    /\ c \in Wants /\ props[p].op # "deprecate"
    /\ status[c] \in {"draft", "stable"} /\ "human" \notin verifiedBy[c]
    /\ reads[c] = p /\ page[c] = "ours"

\* The sovereign's approval of p verifies it as well: they want it, and somebody else wrote it,
\* for nobody approves their own
Wanted(p) == /\ props[p].approver = "human"
             /\ props[p].target \in Wants /\ props[p].op # "deprecate"

\* What a commit does to the Canon and to its Proposal: the only thing that writes content. A commit
\* hook may have changed the content on the way (asShown = FALSE). Where there is none (hooked
\* = FALSE), nothing can, and the commit has the verification too
Commit(p, asShown) ==
    LET c == props[p].target
        op == props[p].op
        whole == ~hooked /\ Wanted(p) IN
    /\ ~hooked => asShown
    /\ reads' = [reads EXCEPT ![c] = IF asShown THEN p ELSE 0]
    /\ page' = [page EXCEPT ![c] = IF asShown THEN "ours" ELSE "theirs"]
    /\ status' = [status EXCEPT ![c] =
                     IF op = "deprecate" THEN "deprecated" ELSE IF whole THEN "stable" ELSE "draft"]
    /\ author' = [author EXCEPT ![c] =
                     IF op = "deprecate" THEN @ ELSE props[p].by]
    \* When content changes, earlier verification becomes history
    /\ verifiedBy' = [verifiedBy EXCEPT ![c] =
                     IF op = "deprecate" THEN @ ELSE IF whole THEN {"human"} ELSE {}]
    /\ rev' = [rev EXCEPT ![c] = @ + 1]
    /\ place' = [place EXCEPT ![p] = rev[c] + 1]
    /\ props' = [props EXCEPT ![p] = Ended(p, "applied")]
    /\ UNCHANGED loose

\* Inscribe: the commit. It needs no pen: a git started before a crash may still finish after it.
Inscribe(p) ==
    /\ torn = p /\ git
    /\ props[p].state = "approved"
    /\ \E asShown \in BOOLEAN : Commit(p, asShown)
    /\ torn' = 0 /\ git' = FALSE
    /\ UNCHANGED <<picked, nextP, pen, told, crashes, hooked>>

\* The verification that goes with the sovereign's pick, when the content went first: its files, then
\* its commit
WriteVouch(p) ==
    /\ pen = p /\ torn = 0 /\ Due(p)
    /\ torn' = p /\ git' = TRUE
    /\ UNCHANGED <<canon, picked, props, nextP, pen, told, crashes, hooked>>

Vouched(c) ==
    /\ verifiedBy' = [verifiedBy EXCEPT ![c] = @ \cup {"human"}]
    /\ status' = [status EXCEPT ![c] = "stable"]

Vouch(p) ==
    /\ torn = p /\ git /\ Due(p)
    /\ Vouched(props[p].target)
    /\ torn' = 0 /\ git' = FALSE
    /\ UNCHANGED <<author, rev, reads, page, loose, place, picked, props, nextP, pen, told, crashes,
                   hooked>>

\* TakePen, Write, Inscribe and Record as one, for a model without crashes
InscribeAtOnce(p) ==
    /\ props[p].state = "approved" /\ Fits(p) /\ ~loose[props[p].target]
    /\ \E asShown \in BOOLEAN : Commit(p, asShown)
    /\ told' = [told EXCEPT ![p] = "applied"]
    /\ UNCHANGED <<picked, nextP, pen, torn, git, crashes, hooked>>

\* WriteVouch and Vouch as one
VouchAtOnce(p) ==
    /\ Due(p)
    /\ Vouched(props[p].target)
    /\ UNCHANGED <<author, rev, reads, page, loose, place, picked, props, nextP, desk>>

\* Conflict: the recheck fails, and the Proposal ends there
Refuse(p) ==
    /\ (Steps => pen = p) /\ torn = 0
    /\ props[p].state = "approved" /\ ~Fits(p)
    /\ props' = [props EXCEPT ![p] = Ended(p, "rejected")]
    /\ told' = [told EXCEPT ![p] = "rejected"]
    /\ pen' = 0
    /\ UNCHANGED <<canon, picked, nextP, torn, git, crashes, hooked>>

\* The Ledger hears of the commit, once nothing more is due on it: until then the Proposal is taken
\* up again after a crash
Record(p) ==
    /\ pen = p /\ props[p].state = "applied" /\ torn = 0 /\ ~Due(p)
    /\ told' = [told EXCEPT ![p] = "applied"]
    /\ pen' = 0
    /\ UNCHANGED <<canon, picked, props, nextP, torn, git, crashes, hooked>>

\* The holder of the pen dies where it stands, with its git or without, or gives up and puts its
\* files back (a dirty work tree, a commit hook that says no). The Proposal stays approved, to be
\* tried again.
Crash ==
    /\ pen # 0 /\ crashes < MaxCrashes
    /\ pen' = 0 /\ crashes' = crashes + 1
    /\ \/ torn' = torn /\ git' \in {git, FALSE}
       \/ torn' = 0 /\ git' = FALSE
    /\ UNCHANGED <<canon, picked, props, nextP, told, hooked>>

\* A git that outlived its holder ends without a commit, and nobody is there to put the files back
Abandon ==
    /\ pen = 0 /\ git
    /\ git' = FALSE
    /\ UNCHANGED <<canon, picked, props, nextP, pen, torn, told, crashes, hooked>>

\* Independent verification: an author cannot verify their own content, and only committed content
\* can be verified. The sovereign verifies by a pick alone (Vouch).
Verify(c, actor) ==
    /\ actor # "human" /\ page[c] = "ours"
    /\ torn # 0 => props[torn].target # c
    /\ status[c] \in {"draft", "stable"}
    /\ actor # author[c]
    /\ actor \notin verifiedBy[c]
    /\ LET vs == verifiedBy[c] \cup {actor} IN
         /\ verifiedBy' = [verifiedBy EXCEPT ![c] = vs]
         /\ status' = [status EXCEPT ![c] =
                IF (c \in HumanOnly /\ "human" \in vs) \/ (c \notin HumanOnly /\ vs # {})
                  THEN "stable" ELSE @]
    /\ UNCHANGED <<author, rev, reads, page, loose, place, picked, props, nextP, desk>>

Decide == \E p \in PIds : \/ \E a \in Verifiers : Approve(p, a)
                          \/ Reject(p)
Apply  == IF Steps
          THEN Abandon \/ \E p \in PIds :
                   \/ TakePen(p) \/ Write(p) \/ Inscribe(p) \/ WriteVouch(p) \/ Vouch(p)
                   \/ Refuse(p) \/ Record(p)
          ELSE \E p \in PIds : InscribeAtOnce(p) \/ VouchAtOnce(p) \/ Refuse(p)

Done == /\ nextP = MaxProposals + 1 \/ \A c \in Concepts, op \in Ops : ~Valid(op, c)
        /\ \A p \in PIds : p < nextP => props[p].state \in {"applied", "rejected"}
        /\ \A p \in PIds : props[p].state = "applied" => told[p] = "applied" /\ ~Due(p)
        /\ UNCHANGED vars

Submit(c) == \E op \in Ops, by \in Authors : Propose(c, op, by)
Carry     == \E c \in Ways : Submit(c) \/ Moot(c)
Keep      == \E c \in Strangers : KeepFound(c)

Next ==
    \/ \E c \in Concepts \ Ways : Submit(c)
    \/ \E c \in Ways, op \in Ops : Pick(c, op)
    \/ Carry \/ Keep
    \/ \E c \in Strangers : Behind(c) \/ PutBack(c)
    \/ Decide \/ Apply \/ Crash
    \/ \E c \in Concepts, a \in Verifiers : Verify(c, a)
    \/ Done

\* Assumption: the decision maker (Captain/human) eventually answers a Petition, and an approved
\* Proposal, or a pick that is on record, is eventually tried again, also when its page is written over
\* time and again; and text on a page that a change waits for is eventually in git
Spec == Init /\ [][Next]_vars /\ WF_vars(Decide) /\ SF_vars(Apply) /\ WF_vars(Carry) /\ WF_vars(Keep)

---------------------------------------------------------------------------
(* Properties *)

TypeOK ==
    /\ status \in [Concepts -> {"absent", "draft", "stable", "deprecated"}]
    /\ \A c \in Concepts : verifiedBy[c] \subseteq Verifiers /\ reads[c] \in {0} \cup PIds
    /\ page \in [Concepts -> {"ours", "theirs"}] /\ place \in [PIds -> {0} \cup PIds]
    /\ \A c \in Concepts : loose[c] => page[c] = "theirs"
    /\ picked \in [Ways -> {"none"} \cup Ops]

\* Article 4: stable has a currently valid verification by someone other than the author
StableIsIndependentlyVerified ==
    \A c \in Concepts : status[c] = "stable" =>
        /\ verifiedBy[c] # {}
        /\ author[c] \notin verifiedBy[c]

\* Article 1: if a Philosophy concept is stable, a human verified it
SovereignPhilosophy ==
    \A c \in HumanOnly : status[c] = "stable" => "human" \in verifiedBy[c]

\* Article 1: only a human approves a Philosophy Proposal
HumanApprovesPhilosophy ==
    \A p \in PIds : (props[p].target \in HumanOnly /\ props[p].state \in {"approved", "applied"})
                       => props[p].approver = "human"

\* Article 1: what carries the sovereign's name is what they were shown when they approved it, made
\* by somebody else, and something they can want into being
VerifiedAsShown ==
    \A c \in Concepts : "human" \in verifiedBy[c] =>
        /\ c \in Wants
        /\ status[c] = "stable" => \E p \in PIds :
               /\ reads[c] = p /\ props[p].target = c /\ props[p].state = "applied"
               /\ props[p].approver = "human" /\ props[p].by # "human"

\* Article 1: a rule that work is held to is in the sovereign's words, as Theseus wrote them down and
\* showed them, and came of their pick, whatever anybody wrote on its page. So is a page that Theseus
\* made stable
OnlyAPickMakesAWay ==
    \A c \in Ways :
        /\ HeldTo(c) # 0 => LET p == HeldTo(c) IN
               /\ p \in PIds /\ props[p].target = c /\ props[p].state = "applied"
               /\ props[p].by = "captain" /\ props[p].approver = "human"
        /\ status[c] = "stable" => \E p \in PIds :
               /\ reads[c] = p /\ props[p].target = c
               /\ props[p].by = "captain" /\ props[p].approver = "human"

\* A pick is one commit wherever no hook can change it on the way: nothing is due after it
OnePickOneCommit == ~hooked => \A p \in PIds : ~Due(p)

\* One pick is enough: when the Ledger says that it is done, nothing is left to ask about
PickedOnce ==
    Steps => \A p \in PIds : told[p] = "applied" => ~Due(p)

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
            /\ torn # 0 => (props[torn].state = "approved" /\ Fits(torn)) \/ Due(torn)

\* Article 5: the Ledger says of an inscription only what happened
ToldTruly == \A p \in PIds : told[p] # "none" => props[p].state = told[p]

Invariants == TypeOK /\ StableIsIndependentlyVerified /\ SovereignPhilosophy
              /\ HumanApprovesPhilosophy /\ NoSelfApproval /\ VerifiedAsShown /\ PickedOnce
              /\ OnePickOneCommit
              /\ OnlyAPickMakesAWay
              /\ InscribedOnce /\ TornFits /\ ToldTruly

\* Article 1: what work is held to changes only when a change they decided is applied: no page that
\* anybody writes or takes away makes a rule, changes one or ends one
OnlyPicksChangeWhatHolds ==
    [][\A c \in Ways : HeldTo(c)' # HeldTo(c) => \E p \in PIds :
          /\ told[p] = "none" /\ told'[p] = "applied"
          /\ props[p].target = c /\ props[p].approver = "human"]_vars

\* Theseus proposes a change to a rule only when they picked it, and a pick that is on record is
\* proposed, whatever crashes, unless it makes no sense any more
OnlyPickedIsProposed ==
    [][nextP' # nextP /\ props'[nextP].target \in Ways
          => picked[props'[nextP].target] = props'[nextP].op]_vars
NoPickLost ==
    [][\A c \in Ways : picked'[c] # picked[c] /\ picked[c] # "none" =>
          \/ nextP' = nextP + 1 /\ props'[nextP].target = c /\ props'[nextP].op = picked[c]
          \/ ~Valid(picked[c], c)]_vars
EveryPickCarried == \A c \in Ways : (picked[c] # "none") ~> (picked[c] = "none")

\* The owner's text is theirs: while git does not have what is on a page, nothing writes that page.
\* What ends that is a commit of the very words that stand there
NothingUncommittedLost ==
    [][\A c \in Concepts : loose[c] =>
          <<status[c], verifiedBy[c], rev[c], reads[c], page[c]>>' =
          <<status[c], verifiedBy[c], rev[c], reads[c], page[c]>>]_vars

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

\* Every pick on what the sovereign wants verifies it, unless it was made different first
EveryPickVouched == \A p \in PIds : Due(p) ~> ~Due(p)

\* Every Proposal is eventually resolved (applied or rejected)
EveryProposalResolved ==
    \A p \in PIds : (props[p].state = "open") ~> (props[p].state \in {"applied", "rejected"})

=============================================================================
