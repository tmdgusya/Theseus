------------------------------ MODULE Fantasy ------------------------------
(***************************************************************************)
(* Fantasy tasks and lineage: even through dreams, the Thread reaches      *)
(* reality.                                                                *)
(*                                                                         *)
(* The engine stamps each run (execution) with its origin. The model       *)
(* cannot write it.                                                        *)
(*   waking  a real run while awake                                        *)
(*   dream   a practice run that solves a fantasy task                     *)
(*   gate    an exam set run of the gate harness                           *)
(*                                                                         *)
(* A fantasy task is born anchored to one real run. It is admitted only    *)
(* if its machine oracle passes the reference solution and fails the       *)
(* empty one. Replay carries only waking runs into Canon knowledge. An     *)
(* improvement is motivated by a real run, and the only grounds for        *)
(* applying it are exam set runs. No record is ever deleted.               *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxExec, MaxFant, MaxImp

VARIABLES execs,      \* run records: [origin, fant] (fant = 0 means unrelated to fantasy)
          fants,      \* fantasy tasks: [anchor, status, refOk, emptyFails]
          imps,       \* improvements: [motivatedBy, practice, gate, applied]
          knowledge   \* runs that Replay carried into Canon knowledge

vars == <<execs, fants, imps, knowledge>>

Ids(s) == 1..Len(s)
WakingIds == {e \in Ids(execs) : execs[e].origin = "waking"}
DreamIds  == {e \in Ids(execs) : execs[e].origin = "dream"}
Practiced == {execs[e].fant : e \in DreamIds}

TypeOK ==
  /\ \A e \in Ids(execs) : execs[e].origin \in {"waking", "dream", "gate"}
  /\ \A f \in Ids(fants) : fants[f].status \in {"born", "admitted", "rejected", "retired"}
  /\ knowledge \subseteq Ids(execs)

Init == execs = <<>> /\ fants = <<>> /\ imps = <<>> /\ knowledge = {}

(* Real work while awake *)
WakingRun ==
  /\ Len(execs) < MaxExec
  /\ execs' = Append(execs, [origin |-> "waking", fant |-> 0])
  /\ UNCHANGED <<fants, imps, knowledge>>

(* Birth of a fantasy task: the anchor must be a real run. The oracle's quality is not yet known *)
Generate ==
  /\ Len(fants) < MaxFant
  /\ \E a \in WakingIds, ok \in BOOLEAN, disc \in BOOLEAN :
       fants' = Append(fants, [anchor |-> a, status |-> "born", refOk |-> ok, emptyFails |-> disc])
  /\ UNCHANGED <<execs, imps, knowledge>>

(* Admission: the reference solution must pass and the empty one must fail *)
Admit ==
  \E f \in Ids(fants) :
    /\ fants[f].status = "born" /\ fants[f].refOk /\ fants[f].emptyFails
    /\ fants' = [fants EXCEPT ![f].status = "admitted"]
    /\ UNCHANGED <<execs, imps, knowledge>>

(* Filtering: not deleted, kept as stillborn *)
Reject ==
  \E f \in Ids(fants) :
    /\ fants[f].status = "born" /\ ~(fants[f].refOk /\ fants[f].emptyFails)
    /\ fants' = [fants EXCEPT ![f].status = "rejected"]
    /\ UNCHANGED <<execs, imps, knowledge>>

(* Rehearse: solve only admitted tasks. The engine stamps origin = dream *)
Attempt ==
  /\ Len(execs) < MaxExec
  /\ \E f \in Ids(fants) :
       /\ fants[f].status = "admitted"
       /\ execs' = Append(execs, [origin |-> "dream", fant |-> f])
  /\ UNCHANGED <<fants, imps, knowledge>>

Retire ==
  \E f \in Ids(fants) :
    /\ fants[f].status = "admitted"
    /\ fants' = [fants EXCEPT ![f].status = "retired"]
    /\ UNCHANGED <<execs, imps, knowledge>>

(* Replay: only real experience becomes knowledge *)
Replay ==
  \E e \in Ids(execs) :
    /\ e \notin knowledge /\ execs[e].origin = "waking"
    /\ knowledge' = knowledge \cup {e}
    /\ UNCHANGED <<execs, fants, imps>>

(* Improvement: motivated by a real run, practice evidence from fantasy tasks *)
Propose ==
  /\ Len(imps) < MaxImp
  /\ \E m \in (SUBSET WakingIds) \ {{}}, p \in SUBSET Practiced :
       imps' = Append(imps, [motivatedBy |-> m, practice |-> p, gate |-> {}, applied |-> FALSE])
  /\ UNCHANGED <<execs, fants, knowledge>>

(* Gate: create fresh exam set runs and use them as grounds *)
GateRun ==
  /\ Len(execs) < MaxExec
  /\ \E i \in Ids(imps) :
       /\ ~imps[i].applied
       /\ execs' = Append(execs, [origin |-> "gate", fant |-> 0])
       /\ imps' = [imps EXCEPT ![i].gate = @ \cup {Len(execs) + 1}]
  /\ UNCHANGED <<fants, knowledge>>

Apply ==
  \E i \in Ids(imps) :
    /\ ~imps[i].applied /\ imps[i].gate /= {}
    /\ imps' = [imps EXCEPT ![i].applied = TRUE]
    /\ UNCHANGED <<execs, fants, knowledge>>

Terminated == Len(execs) = MaxExec /\ UNCHANGED vars

Next == WakingRun \/ Generate \/ Admit \/ Reject \/ Attempt \/ Retire
        \/ Replay \/ Propose \/ GateRun \/ Apply \/ Terminated

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* Every fantasy task is anchored to a real run (no fantasy of a fantasy)
AnchorIsReal == \A f \in Ids(fants) : execs[fants[f].anchor].origin = "waking"

\* Dreams do not become knowledge: Replay takes only real runs as input
DreamNeverConsolidated == \A e \in knowledge : execs[e].origin = "waking"

\* An admitted task's oracle discriminates
AdmittedDiscriminates ==
  \A f \in Ids(fants) : fants[f].status \in {"admitted", "retired"} =>
                          fants[f].refOk /\ fants[f].emptyFails

\* Tasks not admitted are not solved
AttemptOnlyAdmitted ==
  \A e \in DreamIds : fants[execs[e].fant].status \in {"admitted", "retired"}

\* Fantasy never gates: the only grounds for applying are exam set runs
FantasyNeverGates ==
  \A i \in Ids(imps) : \A g \in imps[i].gate : execs[g].origin = "gate"

\* The reason to improve lies in reality: fantasy is only practice evidence, never a reason to change
MotivatedByReality ==
  \A i \in Ids(imps) : imps[i].motivatedBy /= {} /\
                       \A e \in imps[i].motivatedBy : execs[e].origin = "waking"

\* An applied plank traces back to its exam grounds and its real motivation
AppliedIsTraceable ==
  \A i \in Ids(imps) : imps[i].applied => imps[i].gate /= {} /\ imps[i].motivatedBy /= {}

\* Lineage is never deleted or rewritten
LineageAppendOnly ==
  [][ /\ Len(execs') >= Len(execs) /\ \A e \in Ids(execs) : execs'[e] = execs[e]
      /\ Len(fants') >= Len(fants)
      /\ \A f \in Ids(fants) : fants'[f].anchor = fants[f].anchor ]_vars
=============================================================================
