----------------------------- MODULE AgentLoop -----------------------------
(***************************************************************************)
(* theseus-agent의 범용 에이전트 루프.                                      *)
(*                                                                         *)
(* provider와 무관한 루프의 안전성을 명세한다:                              *)
(*  - 모든 tool call은 정확히 한 번, 호출 순서대로, 바로 뒤에 결과를 받는다 *)
(*  - transcript는 append-only다 (판자 원칙)                                *)
(*  - LLM 요청은 미해결 tool call이 없을 때만 나간다                         *)
(*  - 중단 뒤에는 새 tool이 시작되지 않는다                                 *)
(*  - steering/follow-up 메시지는 사라지지 않는다 (소비되거나 반환된다)     *)
(*  - 예산(turn 수) 안에서 루프는 반드시 끝난다                             *)
(*                                                                         *)
(* 액션 이름은 Rust 이벤트 이름과 1:1로 대응한다 (trace validation 근거).  *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxTurns,   \* 예산: 최대 LLM 요청 수
          MaxCalls,   \* 한 assistant 메시지의 최대 tool call 수
          MaxSteers   \* 사용자가 주입할 수 있는 steering 메시지 수

VARIABLES phase,       \* "idle" | "requesting" | "executing" | "done"
          transcript,  \* append-only 메시지 열
          base, k,     \* 현재 배치의 tool call id 범위: base .. base+k-1
          running,     \* 실행 중인 tool call id
          finished,    \* 실행을 마쳤으나 아직 transcript에 커밋되지 않은 id
          steerQ,      \* 대기 중인 steering 메시지 수
          steersUsed,  \* 지금까지 주입된 steering 메시지 수
          consumed,    \* transcript에 들어간 steering 메시지 수
          returned,    \* 루프 종료 시 호출자에게 반환된 메시지 수
          turns,       \* 지금까지의 LLM 요청 수
          aborted,     \* 중단 신호
          nextId,      \* 다음 tool call id
          stopReason   \* "none" | "stop" | "budget" | "error" | "aborted"

vars == <<phase, transcript, base, k, running, finished, steerQ, steersUsed,
          consumed, returned, turns, aborted, nextId, stopReason>>

Msg(kind, id, calls) == [kind |-> kind, id |-> id, calls |-> calls]
SteerMsg == Msg("steer", 0, {})

Pending == IF phase = "executing" THEN base..(base + k - 1) ELSE {}
Results == [j \in 1..k |-> Msg("result", base + j - 1, {})]

\* 루프를 끝낼 때: 남은 steering 메시지는 버리지 않고 호출자에게 돌려준다.
Finish(reason) ==
    /\ phase' = "done"
    /\ stopReason' = reason
    /\ returned' = returned + steerQ
    /\ steerQ' = 0

---------------------------------------------------------------------------
Init ==
    /\ phase = "idle"
    /\ transcript = <<>>
    /\ base = 1 /\ k = 0
    /\ running = {} /\ finished = {}
    /\ steerQ = 0 /\ steersUsed = 0 /\ consumed = 0 /\ returned = 0
    /\ turns = 0
    /\ aborted = FALSE
    /\ nextId = 1
    /\ stopReason = "none"

\* AgentStart: 사용자 프롬프트로 루프 시작
AgentStart ==
    /\ phase = "idle"
    /\ phase' = "requesting"
    /\ transcript' = Append(transcript, Msg("user", 0, {}))
    /\ UNCHANGED <<base, k, running, finished, steerQ, steersUsed, consumed,
                   returned, turns, aborted, nextId, stopReason>>

\* MessageEnd(assistant) + tool call n개
RespondWithTools(n) ==
    /\ phase = "requesting" /\ ~aborted /\ turns < MaxTurns
    /\ transcript' = Append(transcript, Msg("assistant", 0, nextId..(nextId + n - 1)))
    /\ turns' = turns + 1
    /\ phase' = "executing"
    /\ base' = nextId /\ k' = n /\ nextId' = nextId + n
    /\ UNCHANGED <<running, finished, steerQ, steersUsed, consumed, returned,
                   aborted, stopReason>>

\* MessageEnd(assistant), tool call 없음, follow-up 대기 없음 -> AgentEnd
RespondFinal ==
    /\ phase = "requesting" /\ ~aborted /\ turns < MaxTurns
    /\ steerQ = 0
    /\ transcript' = Append(transcript, Msg("assistant", 0, {}))
    /\ turns' = turns + 1
    /\ Finish("stop")
    /\ UNCHANGED <<base, k, running, finished, steersUsed, consumed, aborted, nextId>>

\* MessageEnd(assistant), tool call 없음, follow-up 대기 -> 다음 turn
RespondFinalFollowUp ==
    /\ phase = "requesting" /\ ~aborted /\ turns < MaxTurns
    /\ steerQ > 0
    /\ transcript' = Append(Append(transcript, Msg("assistant", 0, {})), SteerMsg)
    /\ turns' = turns + 1
    /\ steerQ' = steerQ - 1 /\ consumed' = consumed + 1
    /\ UNCHANGED <<phase, base, k, running, finished, steersUsed, returned,
                   aborted, nextId, stopReason>>

\* provider 에러는 예외가 아니라 값이다: 요청 단계에서 루프를 끝낸다
ProviderError ==
    /\ phase = "requesting" /\ ~aborted
    /\ Finish("error")
    /\ UNCHANGED <<transcript, base, k, running, finished, steersUsed, consumed,
                   turns, aborted, nextId>>

BudgetExhausted ==
    /\ phase = "requesting" /\ ~aborted /\ turns = MaxTurns
    /\ Finish("budget")
    /\ UNCHANGED <<transcript, base, k, running, finished, steersUsed, consumed,
                   turns, aborted, nextId>>

\* ToolExecutionStart(i): 병렬 실행, 순서는 임의
ToolExecutionStart(i) ==
    /\ phase = "executing" /\ ~aborted
    /\ i \in Pending \ (running \cup finished)
    /\ running' = running \cup {i}
    /\ UNCHANGED <<phase, transcript, base, k, finished, steerQ, steersUsed,
                   consumed, returned, turns, aborted, nextId, stopReason>>

\* ToolExecutionEnd(i): 완료 순서는 임의 (중단 후에도 협조적 취소로 끝난다)
ToolExecutionEnd(i) ==
    /\ i \in running
    /\ running' = running \ {i}
    /\ finished' = finished \cup {i}
    /\ UNCHANGED <<phase, transcript, base, k, steerQ, steersUsed, consumed,
                   returned, turns, aborted, nextId, stopReason>>

\* TurnEnd: 모든 결과를 호출 순서대로 한 번에 커밋, 그 뒤에 steering 하나 주입
CommitResults ==
    /\ phase = "executing" /\ ~aborted
    /\ finished = Pending
    /\ transcript' = IF steerQ > 0 THEN Append(transcript \o Results, SteerMsg)
                                   ELSE transcript \o Results
    /\ steerQ' = IF steerQ > 0 THEN steerQ - 1 ELSE 0
    /\ consumed' = IF steerQ > 0 THEN consumed + 1 ELSE consumed
    /\ finished' = {} /\ k' = 0
    /\ phase' = "requesting"
    /\ UNCHANGED <<base, running, steersUsed, returned, turns, aborted, nextId,
                   stopReason>>

\* 환경: 사용자가 진행 중인 run에 말을 건다
Steer ==
    /\ phase \in {"requesting", "executing"} /\ ~aborted
    /\ steersUsed < MaxSteers
    /\ steerQ' = steerQ + 1 /\ steersUsed' = steersUsed + 1
    /\ UNCHANGED <<phase, transcript, base, k, running, finished, consumed,
                   returned, turns, aborted, nextId, stopReason>>

\* 환경: 중단 신호 (CancellationToken)
Abort ==
    /\ phase \in {"requesting", "executing"} /\ ~aborted
    /\ aborted' = TRUE
    /\ UNCHANGED <<phase, transcript, base, k, running, finished, steerQ,
                   steersUsed, consumed, returned, turns, nextId, stopReason>>

\* 중단 정리: 실행 중인 tool이 모두 끝난 뒤, 미해결 call 전부에 결과(실제 또는 aborted)를 채운다
AbortSettle ==
    /\ aborted /\ phase # "done" /\ running = {}
    /\ transcript' = IF phase = "executing" THEN transcript \o Results ELSE transcript
    /\ finished' = {} /\ k' = 0
    /\ Finish("aborted")
    /\ UNCHANGED <<base, running, steersUsed, consumed, turns, aborted, nextId>>

System ==
    \/ AgentStart
    \/ \E n \in 1..MaxCalls : RespondWithTools(n)
    \/ RespondFinal \/ RespondFinalFollowUp
    \/ BudgetExhausted
    \/ \E i \in Pending : ToolExecutionStart(i)
    \/ \E i \in running : ToolExecutionEnd(i)
    \/ CommitResults
    \/ AbortSettle

Environment == Steer \/ Abort \/ ProviderError

\* 종료 상태는 의도된 정지점이다 (그 외의 정지는 deadlock으로 검출된다)
Terminated == phase = "done" /\ UNCHANGED vars

Next == System \/ Environment \/ Terminated

Spec == Init /\ [][Next]_vars /\ WF_vars(System)

---------------------------------------------------------------------------
(* 성질 *)

TypeOK ==
    /\ phase \in {"idle", "requesting", "executing", "done"}
    /\ stopReason \in {"none", "stop", "budget", "error", "aborted"}
    /\ running \subseteq Pending /\ finished \subseteq Pending
    /\ running \cap finished = {}
    /\ turns \in 0..MaxTurns

CallIds == UNION {transcript[i].calls : i \in 1..Len(transcript)}
ResultIdx(id) == {i \in 1..Len(transcript) :
                    transcript[i].kind = "result" /\ transcript[i].id = id}
MinOf(S) == CHOOSE m \in S : \A x \in S : m <= x

\* tool call 하나당 결과는 많아야 하나
AtMostOnce == \A id \in CallIds : Cardinality(ResultIdx(id)) <= 1

\* LLM에 요청을 보낼 수 있는 상태(또는 종료)에서는 모든 call이 결과를 가진다
PairedBeforeRequest ==
    phase \in {"requesting", "done"} =>
        \A id \in CallIds : Cardinality(ResultIdx(id)) = 1

\* 결과는 assistant 메시지 바로 뒤에, 호출 순서대로 온다 (provider 공통 요구)
AdjacentOrdered ==
    \A i \in 1..Len(transcript) :
        LET c == transcript[i].calls IN
        (transcript[i].kind = "assistant" /\ c # {}
           /\ i + Cardinality(c) <= Len(transcript))
          => \A j \in 1..Cardinality(c) :
               /\ transcript[i + j].kind = "result"
               /\ transcript[i + j].id = MinOf(c) + j - 1

\* steering 메시지 보존 법칙
NoLostMessages == steersUsed = consumed + returned + steerQ

DoneIsClean == phase = "done" => (running = {} /\ steerQ = 0 /\ stopReason # "none")

Invariants == TypeOK /\ AtMostOnce /\ PairedBeforeRequest /\ AdjacentOrdered
              /\ NoLostMessages /\ DoneIsClean

\* transcript는 append-only (판자 원칙)
AppendOnly ==
    [][ /\ Len(transcript) <= Len(transcript')
        /\ SubSeq(transcript', 1, Len(transcript)) = transcript ]_vars

\* 중단 뒤에는 새 tool이 시작되지 않는다
NoStartAfterAbort == [][aborted => running' \subseteq running]_vars

\* 예산 안에서 루프는 반드시 끝난다 (일단 시작되면)
Terminates == (phase # "idle") ~> (phase = "done")

=============================================================================
