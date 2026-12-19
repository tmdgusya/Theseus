---------------------------- MODULE SelfImprove ----------------------------
(***************************************************************************)
(* Theseus의 자기 개선(RSI): 무엇을 스스로 바꿀 수 있는가.                  *)
(*                                                                         *)
(* 층 (배의 부위)                                                           *)
(*   "rigging" 삭구: 역할 프롬프트, host API 설명, 절차 라이브러리          *)
(*             관문을 통과하면 스스로 반영한다                              *)
(*   "hull"    선체: 엔진 코드, 정책, 새 host 함수                          *)
(*             sovereign 모드: 관문 통과 + 주권자 승인                      *)
(*             auto 모드:      관문 통과면 반영 (주권자가 켜야 한다)        *)
(*   "keel"    용골: 헌장, TLA+ 명세, 평가 기준, 저널 의미론, 이 모드 설정 *)
(*             언제나 주권자 승인. 스스로는 절대 바꾸지 못한다              *)
(*                                                                         *)
(* 관문 = TLC + 테스트 + 평가 세트 + Auditor 독립 검토. 평가 기준 자체가     *)
(* 용골에 있으므로 Theseus는 자기를 채점하는 잣대를 낮출 수 없다.          *)
(*                                                                         *)
(* 반영된 변경이 지표를 떨어뜨리면(퇴행) 삭구와 선체는 스스로 되돌린다.    *)
(* 되돌림도 삭제가 아니라 이전 판자를 다시 대는 새 변경이다(제3조).        *)
(* 헌장 제1조(주권), 제3조(판자), 제4조(출처), 제7조(형식), 제8조(용골).   *)
(***************************************************************************)
EXTENDS Naturals, Sequences

CONSTANTS MaxChanges

Layers == {"rigging", "hull", "keel"}

VARIABLES
  hullMode,  \* "sovereign" | "auto"
  changes    \* 변경 기록의 열 (append-only)

vars == <<hullMode, changes>>

Change == [layer : Layers,
           gates : {"pending", "pass", "fail"},
           approved : BOOLEAN,              \* 주권자(human)의 승인
           status : {"proposed", "applied", "rejected", "rolledback"},
           modeAtApply : {"none", "sovereign", "auto"},
           health : {"ok", "regressed"}]

TypeOK ==
  /\ hullMode \in {"sovereign", "auto"}
  /\ changes \in Seq(Change)
  /\ Len(changes) <= MaxChanges

Init ==
  /\ hullMode = "sovereign"           \* 처음에는 주권식
  /\ changes = <<>>

Ids == 1..Len(changes)

(* Theseus가 회고와 지표에서 개선안을 낸다. 용골 변경도 제안은 할 수 있다 *)
SelfPropose(l) ==
  /\ Len(changes) < MaxChanges
  /\ changes' = Append(changes, [layer |-> l, gates |-> "pending", approved |-> FALSE,
                                 status |-> "proposed", modeAtApply |-> "none", health |-> "ok"])
  /\ UNCHANGED hullMode

(* 관문: TLC, 테스트, 평가, Auditor. 결과는 통과나 실패 *)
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

(* 주권자의 결정: Petition에 승인하거나 거절한다 *)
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

(* 반영: 새 판자를 대고 이전 판자는 보관한다 *)
Apply(i) ==
  /\ CanApply(changes[i])
  /\ changes' = [changes EXCEPT ![i].status = "applied", ![i].modeAtApply = hullMode]
  /\ UNCHANGED hullMode

(* 반영 뒤 지표가 떨어질 수 있다 *)
Regress(i) ==
  /\ changes[i].status = "applied" /\ changes[i].health = "ok"
  /\ changes' = [changes EXCEPT ![i].health = "regressed"]
  /\ UNCHANGED hullMode

(* 삭구와 선체의 퇴행은 스스로 되돌린다. 용골 퇴행은 주권자에게 올라간다 *)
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

(* 선체 모드는 주권자만 바꾼다: 주권식 → YOLO식, 또는 그 반대 *)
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

\* 용골은 주권자의 승인 없이 바뀌지 않는다 (제8조)
KeelOnlyBySovereign == \A i \in Ids : changes[i].layer = "keel" /\ Reached(changes[i]) => changes[i].approved

\* 주권식인 동안 반영된 선체 변경은 모두 승인을 받았다
HullSovereignWhileGuarded ==
  \A i \in Ids : changes[i].layer = "hull" /\ Reached(changes[i]) /\ changes[i].modeAtApply = "sovereign"
                   => changes[i].approved

\* 관문을 통과하지 않은 변경은 반영되지 않는다 (제4·7조)
GatesBeforeApply == \A i \in Ids : Reached(changes[i]) => changes[i].gates = "pass"

\* 선체 모드를 바꾸는 단계는 언제나 주권자의 단계다
ModeOnlyByHuman ==
  [][hullMode' /= hullMode => \E m \in {"sovereign", "auto"} : HumanSetHullMode(m)]_vars

\* 변경 기록은 지워지지 않고, 끝난 변경은 되살아나지 않는다 (제3조)
ChangesAppendOnly ==
  [][/\ Len(changes') >= Len(changes)
     /\ \A i \in Ids : /\ changes'[i].layer = changes[i].layer
                       /\ changes[i].status \in {"rejected", "rolledback"} => changes'[i] = changes[i]]_vars

\* 삭구와 선체의 퇴행은 결국 되돌려진다
RegressionHealed ==
  \A i \in 1..MaxChanges :
    [](i <= Len(changes) /\ changes[i].layer /= "keel" /\ changes[i].status = "applied"
         /\ changes[i].health = "regressed"
       => <>(i <= Len(changes) /\ changes[i].status = "rolledback"))
=============================================================================
