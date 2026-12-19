------------------------------ MODULE Fantasy ------------------------------
(***************************************************************************)
(* 공상 과제와 계보: 꿈을 거쳐도 실은 현실에 닿는다.                       *)
(*                                                                         *)
(* 실행(execution)은 엔진이 origin을 찍는다. 모델은 쓸 수 없다.            *)
(*   waking  깨어 있을 때의 실제 실행                                      *)
(*   dream   공상 과제를 푸는 연습 실행                                     *)
(*   gate    관문 하네스의 시험 세트 실행                                   *)
(*                                                                         *)
(* 공상 과제는 실제 실행 하나에 닻을 내리고 태어난다. 기계 판정기가        *)
(* 참조 풀이는 통과시키고 빈 풀이는 떨어뜨려야 받아들여진다. 되새김은      *)
(* waking만 Canon의 지식으로 옮긴다. 개선안은 실제 실행에서 동기를 얻고,   *)
(* 반영의 근거는 시험 세트 실행뿐이다. 모든 기록은 지워지지 않는다.        *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxExec, MaxFant, MaxImp

VARIABLES execs,      \* 실행 기록: [origin, fant] (fant = 0이면 공상과 무관)
          fants,      \* 공상 과제: [anchor, status, refOk, emptyFails]
          imps,       \* 개선안: [motivatedBy, practice, gate, applied]
          knowledge   \* 되새김이 Canon의 지식으로 옮긴 실행들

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

(* 깨어 있는 실제 일 *)
WakingRun ==
  /\ Len(execs) < MaxExec
  /\ execs' = Append(execs, [origin |-> "waking", fant |-> 0])
  /\ UNCHANGED <<fants, imps, knowledge>>

(* 공상 과제의 탄생: 닻은 실제 실행이어야 한다. 판정기의 질은 아직 모른다 *)
Generate ==
  /\ Len(fants) < MaxFant
  /\ \E a \in WakingIds, ok \in BOOLEAN, disc \in BOOLEAN :
       fants' = Append(fants, [anchor |-> a, status |-> "born", refOk |-> ok, emptyFails |-> disc])
  /\ UNCHANGED <<execs, imps, knowledge>>

(* 받아들이기: 참조 풀이는 통과하고 빈 풀이는 떨어져야 한다 *)
Admit ==
  \E f \in Ids(fants) :
    /\ fants[f].status = "born" /\ fants[f].refOk /\ fants[f].emptyFails
    /\ fants' = [fants EXCEPT ![f].status = "admitted"]
    /\ UNCHANGED <<execs, imps, knowledge>>

(* 거르기: 지우지 않고 사산으로 남긴다 *)
Reject ==
  \E f \in Ids(fants) :
    /\ fants[f].status = "born" /\ ~(fants[f].refOk /\ fants[f].emptyFails)
    /\ fants' = [fants EXCEPT ![f].status = "rejected"]
    /\ UNCHANGED <<execs, imps, knowledge>>

(* 연습: 받아들인 과제만 푼다. 엔진이 origin = dream을 찍는다 *)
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

(* 되새김: 실제 경험만 지식이 된다 *)
Replay ==
  \E e \in Ids(execs) :
    /\ e \notin knowledge /\ execs[e].origin = "waking"
    /\ knowledge' = knowledge \cup {e}
    /\ UNCHANGED <<execs, fants, imps>>

(* 개선안: 동기는 실제 실행, 연습 증거는 공상 과제 *)
Propose ==
  /\ Len(imps) < MaxImp
  /\ \E m \in (SUBSET WakingIds) \ {{}}, p \in SUBSET Practiced :
       imps' = Append(imps, [motivatedBy |-> m, practice |-> p, gate |-> {}, applied |-> FALSE])
  /\ UNCHANGED <<execs, fants, knowledge>>

(* 관문: 시험 세트 실행을 새로 만들어 근거로 삼는다 *)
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
\* 모든 공상 과제의 닻은 실제 실행이다 (공상의 공상은 없다)
AnchorIsReal == \A f \in Ids(fants) : execs[fants[f].anchor].origin = "waking"

\* 꿈은 지식이 되지 않는다: 되새김의 입력은 실제 실행뿐이다
DreamNeverConsolidated == \A e \in knowledge : execs[e].origin = "waking"

\* 받아들인 과제의 판정기는 변별력이 있다
AdmittedDiscriminates ==
  \A f \in Ids(fants) : fants[f].status \in {"admitted", "retired"} =>
                          fants[f].refOk /\ fants[f].emptyFails

\* 받아들이지 않은 과제는 풀지 않는다
AttemptOnlyAdmitted ==
  \A e \in DreamIds : fants[execs[e].fant].status \in {"admitted", "retired"}

\* 공상은 관문이 되지 않는다: 반영의 근거는 시험 세트 실행뿐이다
FantasyNeverGates ==
  \A i \in Ids(imps) : \A g \in imps[i].gate : execs[g].origin = "gate"

\* 개선의 이유는 현실에 있다: 공상은 연습의 증거일 뿐 바꿀 이유가 아니다
MotivatedByReality ==
  \A i \in Ids(imps) : imps[i].motivatedBy /= {} /\
                       \A e \in imps[i].motivatedBy : execs[e].origin = "waking"

\* 반영된 판자는 시험 근거와 실제 동기까지 거슬러 오른다
AppliedIsTraceable ==
  \A i \in Ids(imps) : imps[i].applied => imps[i].gate /= {} /\ imps[i].motivatedBy /= {}

\* 계보는 지워지지도 고쳐지지도 않는다
LineageAppendOnly ==
  [][ /\ Len(execs') >= Len(execs) /\ \A e \in Ids(execs) : execs'[e] = execs[e]
      /\ Len(fants') >= Len(fants)
      /\ \A f \in Ids(fants) : fants'[f].anchor = fants[f].anchor ]_vars
=============================================================================
