------------------------------ MODULE Journal ------------------------------
(***************************************************************************)
(* Code mode의 durable 실행: 저널 재생 의미론.                              *)
(*                                                                         *)
(* 모델이 쓴 스크립트 하나가 host 호출 Prog[1..N]을 순서대로 낸다.          *)
(* 모든 호출은 "의도 커밋 → 효과 → 결과 커밋"을 거친다. 프로세스는         *)
(* 아무 때나 죽을 수 있고, 재개는 같은 스크립트를 처음부터 다시 돌린다.     *)
(* 저널에 결과가 있는 호출은 다시 실행하지 않고 기록된 결과를 돌려준다.     *)
(*                                                                         *)
(* 호출 종류 (host 함수 선언에 붙는 효과 등급)                              *)
(*   "pure"  읽기. 중단되면 다시 실행해도 된다                              *)
(*   "safe"  멱등 효과. 중단되면 다시 실행해도 된다                         *)
(*   "once"  비멱등 외부 효과. 중단되면 다시 실행하지 않고 Interrupted를    *)
(*           스크립트에 던진다(판단은 모델 몫)                              *)
(*   "park"  주권자(사용자)의 답을 기다린다. 실행은 내려가고, 답이 저널에   *)
(*           커밋되면 재생으로 이어진다                                     *)
(*                                                                         *)
(* 액션 이름 = Rust 이벤트 이름 (JournalIntent, JournalEffect, ...).        *)
(* 헌장 제4조(출처), 제5조(정직), 제6조(절제: intent 먼저), 제1조(주권).    *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxCrashes, Results

Prog == <<"pure", "once", "park", "safe", "once">>
N    == Len(Prog)
Idx  == 1..N
INTERRUPTED == "interrupted"
NONE == "none"
IDLE == <<0, NONE>>   \* inflight 없음

VARIABLES
  status,     \* "running" | "down" | "parked" | "done"
  pc,         \* 이번 패스에서 스크립트가 다음에 낼 호출 번호 (N+1이면 끝)
  journal,    \* 영속: i -> [st |-> "none"|"intent"|"done", res |-> 결과]
  effects,    \* 실제로 일어난 외부 효과 횟수 (관찰용 역사 변수)
  inflight,   \* 이번 패스에서 효과는 났지만 결과가 아직 커밋되지 않은 [i, r]
  mine,       \* 이번 패스에서 이 프로세스가 의도를 커밋한 호출들
  observed,   \* 이번 패스에서 스크립트가 받은 결과
  crashes

vars == <<status, pc, journal, effects, inflight, mine, observed, crashes>>

Entry == [st : {"none", "intent", "done"}, res : Results \cup {INTERRUPTED, NONE}]

TypeOK ==
  /\ status \in {"running", "down", "parked", "done"}
  /\ pc \in 1..(N + 1)
  /\ journal \in [Idx -> Entry]
  /\ effects \in [Idx -> Nat]
  /\ inflight \in (Idx \X Results) \cup {IDLE}
  /\ mine \subseteq Idx
  /\ observed \in [Idx -> Results \cup {INTERRUPTED, NONE}]
  /\ crashes \in 0..MaxCrashes

Init ==
  /\ status = "running"
  /\ pc = 1
  /\ journal = [i \in Idx |-> [st |-> "none", res |-> NONE]]
  /\ effects = [i \in Idx |-> 0]
  /\ inflight = IDLE
  /\ mine = {}
  /\ observed = [i \in Idx |-> NONE]
  /\ crashes = 0

Running(i) == status = "running" /\ pc = i /\ inflight = IDLE

(* 스크립트가 처음 보는 호출을 낸다: 효과 전에 의도를 커밋한다 *)
JournalIntent(i) ==
  /\ Running(i)
  /\ journal[i].st = "none"
  /\ journal' = [journal EXCEPT ![i].st = "intent"]
  /\ mine' = mine \cup {i}
  /\ IF Prog[i] = "park"
       THEN status' = "parked"     \* Petition을 띄우고 실행을 내린다
       ELSE UNCHANGED status
  /\ UNCHANGED <<pc, effects, inflight, observed, crashes>>

(* 효과를 낸다. 의도가 이번 패스의 것이거나, 다시 실행해도 되는 종류일 때만 *)
CanPerform(i) ==
  /\ journal[i].st = "intent"
  /\ Prog[i] /= "park"
  /\ (i \in mine \/ Prog[i] \in {"pure", "safe"})

JournalEffect(i, r) ==
  /\ Running(i)
  /\ CanPerform(i)
  /\ inflight' = <<i, r>>
  /\ effects' = [effects EXCEPT ![i] = @ + 1]
  /\ mine' = mine \cup {i}
  /\ UNCHANGED <<status, pc, journal, observed, crashes>>

(* 결과를 커밋하고 스크립트에 돌려준다 *)
JournalOutcome ==
  /\ status = "running"
  /\ inflight /= IDLE
  /\ LET i == inflight[1]
         r == inflight[2]
     IN /\ journal' = [journal EXCEPT ![i] = [st |-> "done", res |-> r]]
        /\ observed' = [observed EXCEPT ![i] = r]
        /\ pc' = i + 1
  /\ inflight' = IDLE
  /\ UNCHANGED <<status, effects, mine, crashes>>

(* 재생: 이미 결과가 있는 호출은 실행하지 않고 기록을 돌려준다 *)
JournalReplay(i) ==
  /\ Running(i)
  /\ journal[i].st = "done"
  /\ observed' = [observed EXCEPT ![i] = journal[i].res]
  /\ pc' = i + 1
  /\ UNCHANGED <<status, journal, effects, inflight, mine, crashes>>

(* 앞선 패스의 "once" 의도가 결과 없이 남았다: 다시 하지 않고 중단을 알린다 *)
JournalInterrupted(i) ==
  /\ Running(i)
  /\ journal[i].st = "intent"
  /\ Prog[i] = "once"
  /\ i \notin mine
  /\ journal' = [journal EXCEPT ![i] = [st |-> "done", res |-> INTERRUPTED]]
  /\ observed' = [observed EXCEPT ![i] = INTERRUPTED]
  /\ pc' = i + 1
  /\ UNCHANGED <<status, effects, inflight, mine, crashes>>

(* 주권자가 답한다: 답을 저널에 커밋하면 실행을 다시 올릴 수 있다 *)
SovereignAnswer(r) ==
  /\ status = "parked"
  /\ \E i \in Idx : /\ Prog[i] = "park" /\ journal[i].st = "intent"
                    /\ journal' = [journal EXCEPT ![i] = [st |-> "done", res |-> r]]
  /\ status' = "down"
  /\ UNCHANGED <<pc, effects, inflight, mine, observed, crashes>>

(* 프로세스가 죽는다: 저널과 실제 효과만 남는다 *)
Crash ==
  /\ status = "running"
  /\ crashes < MaxCrashes
  /\ status' = "down"
  /\ crashes' = crashes + 1
  /\ inflight' = IDLE
  /\ mine' = {}
  /\ observed' = [i \in Idx |-> NONE]
  /\ pc' = 1
  /\ UNCHANGED <<journal, effects>>

(* 재개: 같은 스크립트를 처음부터 다시 돌린다 *)
Resume ==
  /\ status = "down"
  /\ status' = "running"
  /\ pc' = 1
  /\ observed' = [i \in Idx |-> NONE]
  /\ mine' = {}
  /\ UNCHANGED <<journal, effects, inflight, crashes>>

ScriptDone ==
  /\ status = "running" /\ pc = N + 1 /\ inflight = IDLE
  /\ status' = "done"
  /\ UNCHANGED <<pc, journal, effects, inflight, mine, observed, crashes>>

Terminated == status = "done" /\ UNCHANGED vars

Progress ==
  \/ \E i \in Idx : JournalIntent(i) \/ JournalReplay(i) \/ JournalInterrupted(i)
                    \/ \E r \in Results : JournalEffect(i, r)
  \/ JournalOutcome \/ Resume \/ ScriptDone

Next ==
  \/ Progress
  \/ \E r \in Results : SovereignAnswer(r)
  \/ Crash
  \/ Terminated

Spec == Init /\ [][Next]_vars /\ WF_vars(Progress)
             /\ WF_vars(\E r \in Results : SovereignAnswer(r))

-----------------------------------------------------------------------------
(* 안전성 *)

\* 비멱등 외부 효과는 크래시가 몇 번 나도 최대 한 번만 일어난다
OnceAtMostOnce == \A i \in Idx : Prog[i] = "once" => effects[i] <= 1

\* 효과보다 의도가 먼저 기록된다 (제6조: intent는 언제나 Ledger에 먼저)
IntentBeforeEffect == \A i \in Idx : effects[i] > 0 => journal[i].st /= "none"

\* 스크립트가 받은 결과는 저널과 같다: 재생은 같은 세계를 보여준다
ReplayConsistent ==
  \A i \in Idx : (observed[i] /= NONE /\ journal[i].st = "done")
                   => observed[i] = journal[i].res

\* 다시 실행해도 되는 호출은 중단을 보지 않는다
RetryableNeverInterrupted ==
  \A i \in Idx : Prog[i] \in {"pure", "safe"} => journal[i].res /= INTERRUPTED

\* 주권자의 답은 사람이 준다: 효과로 만들어지지 않는다 (제1조)
ParkHasNoEffect == \A i \in Idx : Prog[i] = "park" => effects[i] = 0

\* 끝났다면 모든 호출이 결과를 가진다 (제5조: 모든 결말은 보고된다)
DoneIsComplete == status = "done" => \A i \in Idx : journal[i].st = "done"

\* 커밋된 결과는 바뀌지 않는다 (판자 원칙: append-only)
JournalAppendOnly ==
  [][\A i \in Idx : journal[i].st = "done" => journal'[i] = journal[i]]_vars

(* 활성 *)
Terminates == <>(status = "done")
=============================================================================
