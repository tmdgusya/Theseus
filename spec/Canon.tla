------------------------------- MODULE Canon -------------------------------
(***************************************************************************)
(* Canon 거버넌스: 헌장 제1·3·4조의 형식화.                                 *)
(*                                                                         *)
(*  제1조 주권  — Philosophy 개념은 사람의 검증 없이 stable이 될 수 없고,  *)
(*               사람만 Philosophy Proposal을 승인할 수 있다               *)
(*  제3조 판자  — 개념은 삭제되지 않는다. deprecated는 되돌릴 수 없다.      *)
(*               Canon은 승인된 Proposal의 Inscribe로만 바뀐다             *)
(*  제4조 출처  — stable은 독립 검증(작성자가 아닌 검증자)을 요구한다.      *)
(*               내용이 바뀌면 이전 검증은 무효가 된다(OKF verified 규칙)  *)
(*                                                                         *)
(* 동시성: 여러 Crew가 같은 개념에 Proposal을 낼 수 있다. Inscribe 시점에  *)
(* 다시 검사하여 충돌한 Proposal은 거절한다.                                *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Concepts,     \* 모델의 개념 집합
          Phil,         \* 그중 Philosophy(정체성 층) 개념
          MaxProposals  \* 탐색 범위 제한

ASSUME Phil \subseteq Concepts

Authors   == {"crew", "captain"}
Verifiers == {"auditor", "captain", "human"}
Actors    == Authors \cup Verifiers
Ops       == {"create", "update", "deprecate"}
PIds      == 1..MaxProposals

VARIABLES status,     \* [Concepts -> {"absent","draft","stable","deprecated"}]
          author,     \* 현재 내용의 작성자
          verifiedBy, \* 현재 내용에 유효한 검증자 집합
          rev,        \* 내용 리비전 (Inscribe마다 증가)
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

\* Crew 또는 Captain이 변경안을 낸다 (canon.propose). Canon은 바뀌지 않는다.
Propose(c, op, by) ==
    /\ nextP \in PIds
    /\ Valid(op, c)
    /\ props' = [props EXCEPT ![nextP] =
                    [target |-> c, op |-> op, by |-> by,
                     state |-> "open", approver |-> "none"]]
    /\ nextP' = nextP + 1
    /\ UNCHANGED <<status, author, verifiedBy, rev>>

\* 승인: Philosophy는 사람만 (Petition 경유), 작성자는 자기 안을 승인할 수 없다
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

\* Inscribe: Canon에 쓰는 유일한 경로. 시점 재검사로 동시 충돌을 막는다.
Inscribe(p) ==
    LET c == props[p].target
        op == props[p].op IN
    /\ props[p].state = "approved"
    /\ IF Valid(op, c)
         THEN /\ status' = [status EXCEPT ![c] =
                               IF op = "deprecate" THEN "deprecated" ELSE "draft"]
              /\ author' = [author EXCEPT ![c] =
                               IF op = "deprecate" THEN @ ELSE props[p].by]
              \* 내용이 바뀌면 이전 검증은 역사가 된다
              /\ verifiedBy' = [verifiedBy EXCEPT ![c] =
                               IF op = "deprecate" THEN @ ELSE {}]
              /\ rev' = [rev EXCEPT ![c] = @ + 1]
              /\ props' = [props EXCEPT ![p].state = "applied"]
         ELSE /\ props' = [props EXCEPT ![p].state = "rejected"]  \* 충돌
              /\ UNCHANGED <<status, author, verifiedBy, rev>>
    /\ UNCHANGED nextP

\* 독립 검증: 작성자는 자기 내용을 검증할 수 없다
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

\* 가정: 결정권자(Captain/사람)는 결국 Petition에 답한다
Spec == Init /\ [][Next]_vars /\ WF_vars(Decide) /\ WF_vars(Apply)

---------------------------------------------------------------------------
(* 성질 *)

TypeOK ==
    /\ status \in [Concepts -> {"absent", "draft", "stable", "deprecated"}]
    /\ \A c \in Concepts : verifiedBy[c] \subseteq Verifiers

\* 제4조: stable은 작성자가 아닌 누군가의 현재 유효한 검증을 가진다
StableIsIndependentlyVerified ==
    \A c \in Concepts : status[c] = "stable" =>
        /\ verifiedBy[c] # {}
        /\ author[c] \notin verifiedBy[c]

\* 제1조: Philosophy가 stable이면 사람이 검증했다
SovereignPhilosophy ==
    \A c \in Phil : status[c] = "stable" => "human" \in verifiedBy[c]

\* 제1조: Philosophy Proposal은 사람만 승인한다
HumanApprovesPhilosophy ==
    \A p \in PIds : (props[p].target \in Phil /\ props[p].state \in {"approved", "applied"})
                       => props[p].approver = "human"

\* 자기 승인 금지
NoSelfApproval ==
    \A p \in PIds : props[p].approver # "none" => props[p].approver # props[p].by

Invariants == TypeOK /\ StableIsIndependentlyVerified /\ SovereignPhilosophy
              /\ HumanApprovesPhilosophy /\ NoSelfApproval

\* 제3조: 삭제 없음
NoDeletion ==
    [][\A c \in Concepts : status[c] # "absent" => status'[c] # "absent"]_vars

\* 제3조: deprecated는 되돌릴 수 없다 (superseded_by로만 대체)
DeprecationIsFinal ==
    [][\A c \in Concepts : status[c] = "deprecated" => status'[c] = "deprecated"]_vars

\* 제3조: 내용은 Inscribe로만 바뀐다 — 리비전이 바뀌면 바로 그 단계에서 어떤 Proposal이 applied가 되었다
OnlyInscribeWrites ==
    [][\A c \in Concepts : rev'[c] # rev[c] =>
          \E p \in PIds : /\ props[p].state = "approved"
                          /\ props'[p].state = "applied"
                          /\ props[p].target = c]_vars

\* 모든 Proposal은 결국 처리된다 (applied 또는 rejected)
EveryProposalResolved ==
    \A p \in PIds : (props[p].state = "open") ~> (props[p].state \in {"applied", "rejected"})

=============================================================================
