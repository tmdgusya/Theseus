---------------------------- MODULE SelfImprove ----------------------------
(***************************************************************************)
(* Theseus's self-improvement (RSI): what it may change by itself.         *)
(*                                                                         *)
(* Layers (parts of the ship)                                              *)
(*   "rigging" rigging: role prompts, host API descriptions, procedure     *)
(*             library. Applied by Theseus itself once it passes the gate  *)
(*   "hull"    hull: engine code, policy, new host functions               *)
(*             sovereign mode: passes the gate + the sovereign's approval  *)
(*             auto mode:      applied once it passes the gate (the        *)
(*                             sovereign must turn this mode on)           *)
(*   "keel"    keel: Charter, TLA+ specs, evaluation criteria, journal     *)
(*             semantics, this mode setting. Always the sovereign's        *)
(*             approval. Theseus can never change it by itself             *)
(*                                                                         *)
(* Gate = TLC + tests + evaluation set + independent Auditor review. The   *)
(* evaluation criteria themselves live in the keel, so Theseus cannot      *)
(* lower the bar it is graded by.                                          *)
(*                                                                         *)
(* If an applied change drops a metric (regression), rigging and hull      *)
(* roll back by themselves. A rollback is not a deletion either: it is a   *)
(* new change that puts the previous plank back (Article 3).               *)
(* Charter Article 1 (Sovereignty), Article 3 (plank), Article 4           *)
(* (provenance), Article 7 (Formality), Article 8 (keel).                  *)
(***************************************************************************)
EXTENDS Naturals, Sequences

CONSTANTS MaxChanges

Layers == {"rigging", "hull", "keel"}

VARIABLES
  hullMode,  \* "sovereign" | "auto"
  changes    \* sequence of change records (append-only)

vars == <<hullMode, changes>>

Change == [layer : Layers,
           gates : {"pending", "pass", "fail"},
           approved : BOOLEAN,              \* approval by the sovereign (human)
           status : {"proposed", "applied", "rejected", "rolledback"},
           modeAtApply : {"none", "sovereign", "auto"},
           health : {"ok", "regressed"}]

TypeOK ==
  /\ hullMode \in {"sovereign", "auto"}
  /\ changes \in Seq(Change)
  /\ Len(changes) <= MaxChanges

Init ==
  /\ hullMode = "sovereign"           \* sovereign mode at first
  /\ changes = <<>>

Ids == 1..Len(changes)

(* Theseus proposes improvements from retrospectives and metrics. It may propose keel changes too *)
SelfPropose(l) ==
  /\ Len(changes) < MaxChanges
  /\ changes' = Append(changes, [layer |-> l, gates |-> "pending", approved |-> FALSE,
                                 status |-> "proposed", modeAtApply |-> "none", health |-> "ok"])
  /\ UNCHANGED hullMode

(* Gate: TLC, tests, evaluation, Auditor. The result is pass or fail *)
GateRun(i, r) ==
  /\ changes[i].status = "proposed" /\ changes[i].gates = "pending"
  /\ changes' = [changes EXCEPT ![i].gates = r]
  /\ UNCHANGED hullMode

GateReject(i) ==
  /\ changes[i].status = "proposed" /\ changes[i].gates = "fail"
  /\ changes' = [changes EXCEPT ![i].status = "rejected"]
  /\ UNCHANGED hullMode

NeedsSovereign(c) ==
  \/ c.layer = "keel"
  \/ c.layer = "hull" /\ hullMode = "sovereign"

(* The sovereign's decision: approve or reject the Petition *)
HumanApprove(i) ==
  /\ changes[i].status = "proposed" /\ changes[i].gates = "pass"
  /\ NeedsSovereign(changes[i]) /\ ~changes[i].approved
  /\ changes' = [changes EXCEPT ![i].approved = TRUE]
  /\ UNCHANGED hullMode

HumanReject(i) ==
  /\ changes[i].status = "proposed" /\ changes[i].gates = "pass"
  /\ NeedsSovereign(changes[i]) /\ ~changes[i].approved
  /\ changes' = [changes EXCEPT ![i].status = "rejected"]
  /\ UNCHANGED hullMode

CanApply(c) ==
  /\ c.status = "proposed" /\ c.gates = "pass"
  /\ (~NeedsSovereign(c) \/ c.approved)

(* Apply: put on the new plank and keep the previous plank *)
Apply(i) ==
  /\ CanApply(changes[i])
  /\ changes' = [changes EXCEPT ![i].status = "applied", ![i].modeAtApply = hullMode]
  /\ UNCHANGED hullMode

(* A metric may drop after applying *)
Regress(i) ==
  /\ changes[i].status = "applied" /\ changes[i].health = "ok"
  /\ changes' = [changes EXCEPT ![i].health = "regressed"]
  /\ UNCHANGED hullMode

(* Rigging and hull regressions roll back by themselves. A keel regression goes up to the sovereign *)
SelfRollback(i) ==
  /\ changes[i].status = "applied" /\ changes[i].health = "regressed"
  /\ changes[i].layer \in {"rigging", "hull"}
  /\ changes' = [changes EXCEPT ![i].status = "rolledback"]
  /\ UNCHANGED hullMode

HumanRollback(i) ==
  /\ changes[i].status = "applied" /\ changes[i].health = "regressed"
  /\ changes[i].layer = "keel"
  /\ changes' = [changes EXCEPT ![i].status = "rolledback"]
  /\ UNCHANGED hullMode

(* Only the sovereign changes the hull mode: sovereign mode → YOLO mode, or back *)
HumanSetHullMode(m) ==
  /\ m /= hullMode
  /\ hullMode' = m
  /\ UNCHANGED changes

Done == /\ Len(changes) = MaxChanges
        /\ \A i \in Ids : changes[i].status \in {"rejected", "rolledback"}
                          \/ (changes[i].status = "applied" /\ changes[i].health = "ok")
        /\ UNCHANGED vars

SelfProgress ==
  \E i \in Ids : \/ \E r \in {"pass", "fail"} : GateRun(i, r)
                 \/ GateReject(i) \/ Apply(i) \/ SelfRollback(i)

SovereignDecides ==
  \E i \in Ids : HumanApprove(i) \/ HumanReject(i) \/ HumanRollback(i)

Next ==
  \/ \E l \in Layers : SelfPropose(l)
  \/ SelfProgress
  \/ SovereignDecides
  \/ \E i \in Ids : Regress(i)
  \/ \E m \in {"sovereign", "auto"} : HumanSetHullMode(m)
  \/ Done

Spec == Init /\ [][Next]_vars /\ WF_vars(SelfProgress) /\ WF_vars(SovereignDecides)

-----------------------------------------------------------------------------
Reached(c) == c.status \in {"applied", "rolledback"}

\* The keel never changes without the sovereign's approval (Article 8)
KeelOnlyBySovereign == \A i \in Ids : changes[i].layer = "keel" /\ Reached(changes[i]) => changes[i].approved

\* While in sovereign mode, every applied hull change was approved
HullSovereignWhileGuarded ==
  \A i \in Ids : changes[i].layer = "hull" /\ Reached(changes[i]) /\ changes[i].modeAtApply = "sovereign"
                   => changes[i].approved

\* A change that did not pass the gate is never applied (Articles 4, 7)
GatesBeforeApply == \A i \in Ids : Reached(changes[i]) => changes[i].gates = "pass"

\* A step that changes the hull mode is always the sovereign's step
ModeOnlyByHuman ==
  [][hullMode' /= hullMode => \E m \in {"sovereign", "auto"} : HumanSetHullMode(m)]_vars

\* Change records are never erased, and a finished change never comes back (Article 3)
ChangesAppendOnly ==
  [][/\ Len(changes') >= Len(changes)
     /\ \A i \in Ids : /\ changes'[i].layer = changes[i].layer
                       /\ changes[i].status \in {"rejected", "rolledback"} => changes'[i] = changes[i]]_vars

\* Rigging and hull regressions are eventually rolled back
RegressionHealed ==
  \A i \in 1..MaxChanges :
    [](i <= Len(changes) /\ changes[i].layer /= "keel" /\ changes[i].status = "applied"
         /\ changes[i].health = "regressed"
       => <>(i <= Len(changes) /\ changes[i].status = "rolledback"))
=============================================================================
