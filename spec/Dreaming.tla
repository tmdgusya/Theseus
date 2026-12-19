------------------------------ MODULE Dreaming ------------------------------
(***************************************************************************)
(* Theseus의 잠: 언제 잠들고, 꿈속에서 무엇을 하고, 언제 판자를 가는가.    *)
(*                                                                         *)
(* 깨어 있는 동안(사용자나 Crew가 움직이는 동안) Theseus는 판자를 갈지     *)
(* 않는다. 잠은 정해진 시각이 되었거나, 충분히 한가하고 소화할 경험이    *)
(* 쌓였을 때 시작한다. 사용자나 Crew가 움직이면 꿈은 즉시 물러나고, 꿈의  *)
(* 진행은 저널에 남아 다음 잠에서 이어진다.                                *)
(*                                                                         *)
(* 꿈의 단계                                                                *)
(*   replay     되새김: Ledger의 경험을 Canon의 지식으로 (증분 Proposal)    *)
(*   abstract   추상화: 반복된 성공 스크립트에서 절차 후보를               *)
(*   rehearse   연습: 개선 후보를 연습 세트로 시험                          *)
(*   anticipate 예지: 다음 항해를 미리 브리핑, Index 갱신                   *)
(*   report     보고: 아침 보고서. 예산이 끊겨도 반드시 거친다(제5조)      *)
(*                                                                         *)
(* 반영(판자 교체)은 꿈이 끝난 뒤, 아무도 항해하지 않을 때만 한다.         *)
(* 무엇을 반영할 수 있는지는 SelfImprove.tla가 정한다.                      *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS IdleT,        \* 이만큼 한가하면 잠들 수 있다
          Pressure,     \* 소화할 경험(끝난 실행)이 이만큼 쌓여야 한다
          Gap,          \* 두 잠 사이의 최소 간격
          Cap,          \* 한 번의 잠에서 쓸 수 있는 예산
          MaxArrivals   \* 모델 검사를 위한 사용자 방문 횟수 한도

Phases == <<"replay", "abstract", "rehearse", "anticipate", "report">>
NextPhase(p) == CASE p = "replay"     -> "abstract"
                  [] p = "abstract"   -> "rehearse"
                  [] p = "rehearse"   -> "anticipate"
                  [] p = "anticipate" -> "report"
                  [] OTHER            -> "report"

VARIABLES
  mode,        \* "awake" | "dreaming"
  user,        \* 사용자가 함께 있는가
  crew,        \* Crew가 항해 중인가
  idle,        \* 한가한 시간 (상한 IdleT)
  pressure,    \* 지난 잠 이후 끝난 실행 수 (상한 Pressure)
  alarm,       \* 정해진 시각이 되었다
  since,       \* 지난 잠 이후 흐른 시간 (상한 Gap)
  phase,       \* 꿈의 단계. "none"이면 진행 중인 꿈이 없다
  spent,       \* 이번 잠에서 쓴 예산
  staged,      \* 꿈이 만든 변경이 반영을 기다린다
  plank,       \* 판자가 바뀔 때마다 뒤집히는 비트 (관찰용)
  arrivals

vars == <<mode, user, crew, idle, pressure, alarm, since, phase, spent, staged, plank, arrivals>>

TypeOK ==
  /\ mode \in {"awake", "dreaming"}
  /\ user \in BOOLEAN /\ crew \in BOOLEAN
  /\ idle \in 0..IdleT /\ pressure \in 0..Pressure /\ since \in 0..Gap
  /\ alarm \in BOOLEAN
  /\ phase \in {"none", "replay", "abstract", "rehearse", "anticipate", "report"}
  /\ spent \in 0..Cap
  /\ staged \in BOOLEAN /\ plank \in {0, 1}
  /\ arrivals \in 0..MaxArrivals

Init ==
  /\ mode = "awake" /\ user = TRUE /\ crew = FALSE
  /\ idle = 0 /\ pressure = 0 /\ alarm = FALSE /\ since = Gap
  /\ phase = "none" /\ spent = 0 /\ staged = FALSE /\ plank = 0
  /\ arrivals = 0

Cap1(x, m) == IF x < m THEN x + 1 ELSE m

(* 사용자가 돌아오면 꿈은 즉시 물러난다. 진행은 phase에 남는다 *)
UserArrive ==
  /\ ~user /\ arrivals < MaxArrivals
  /\ user' = TRUE /\ idle' = 0 /\ mode' = "awake"
  /\ arrivals' = arrivals + 1
  /\ UNCHANGED <<crew, pressure, alarm, since, phase, spent, staged, plank>>

UserLeave ==
  /\ user /\ user' = FALSE
  /\ UNCHANGED <<mode, crew, idle, pressure, alarm, since, phase, spent, staged, plank, arrivals>>

(* Crew의 항해도 꿈보다 먼저다 *)
CrewStart ==
  /\ ~crew /\ pressure < Pressure
  /\ crew' = TRUE /\ idle' = 0 /\ mode' = "awake"
  /\ UNCHANGED <<user, pressure, alarm, since, phase, spent, staged, plank, arrivals>>

CrewEnd ==
  /\ crew /\ crew' = FALSE /\ pressure' = Cap1(pressure, Pressure)
  /\ UNCHANGED <<mode, user, idle, alarm, since, phase, spent, staged, plank, arrivals>>

Tick ==
  /\ (idle < IdleT /\ ~user /\ ~crew) \/ since < Gap
  /\ idle' = IF ~user /\ ~crew THEN Cap1(idle, IdleT) ELSE idle
  /\ since' = Cap1(since, Gap)
  /\ UNCHANGED <<mode, user, crew, pressure, alarm, phase, spent, staged, plank, arrivals>>

Alarm ==
  /\ ~alarm /\ alarm' = TRUE
  /\ UNCHANGED <<mode, user, crew, idle, pressure, since, phase, spent, staged, plank, arrivals>>

Sailing == user \/ crew

(* 잠든다: 아무도 항해하지 않고, 간격이 지났고, 시각이 되었거나 충분히 한가하고 쌓였다 *)
CanSleep ==
  /\ mode = "awake" /\ ~Sailing /\ since = Gap /\ ~staged
  /\ pressure > 0
  /\ (alarm \/ (idle = IdleT /\ pressure = Pressure))

FallAsleep ==
  /\ CanSleep
  /\ mode' = "dreaming"
  /\ phase' = IF phase = "none" THEN "replay" ELSE phase   \* 물러났던 꿈은 이어서
  /\ UNCHANGED <<user, crew, idle, pressure, alarm, since, spent, staged, plank, arrivals>>

(* 꿈의 한 단계. 예산이 다하면 남은 단계를 건너뛰고 보고로 간다 *)
DreamStep ==
  /\ mode = "dreaming" /\ phase /= "report"
  /\ IF spent < Cap
       THEN /\ spent' = spent + 1 /\ phase' = NextPhase(phase)
       ELSE /\ phase' = "report" /\ UNCHANGED spent
  /\ UNCHANGED <<mode, user, crew, idle, pressure, alarm, since, staged, plank, arrivals>>

(* 보고를 쓰고 깨어난다. 소화한 경험은 비우고, 변경은 반영 대기로 *)
Wake ==
  /\ mode = "dreaming" /\ phase = "report"
  /\ mode' = "awake" /\ phase' = "none" /\ spent' = 0
  /\ pressure' = 0 /\ alarm' = FALSE /\ since' = 0 /\ idle' = 0
  /\ staged' = TRUE
  /\ UNCHANGED <<user, crew, plank, arrivals>>

(* 판자 교체: 꿈 밖에서, 아무도 항해하지 않을 때만 *)
Apply ==
  /\ staged /\ mode = "awake" /\ ~Sailing
  /\ staged' = FALSE /\ plank' = 1 - plank
  /\ UNCHANGED <<mode, user, crew, idle, pressure, alarm, since, phase, spent, arrivals>>

Next ==
  \/ UserArrive \/ UserLeave \/ CrewStart \/ CrewEnd \/ Tick \/ Alarm
  \/ FallAsleep \/ DreamStep \/ Wake \/ Apply

Spec == Init /\ [][Next]_vars
        /\ WF_vars(UserLeave) /\ WF_vars(CrewEnd) /\ WF_vars(Tick)
        /\ WF_vars(FallAsleep) /\ WF_vars(DreamStep) /\ WF_vars(Wake) /\ WF_vars(Apply)

-----------------------------------------------------------------------------
\* 누군가 항해 중이면 Theseus는 깨어 있다 (제1조: 사용자가 먼저)
SailingMeansAwake == Sailing => mode = "awake"

\* 한 번의 잠은 예산을 넘지 않는다 (제6조)
DreamWithinBudget == spent <= Cap

\* 항해 중에는 판자를 갈지 않는다
NoSwapWhileSailing == [][plank' /= plank => ~Sailing /\ mode = "awake"]_vars

\* 잠은 언제나 보고로 끝난다 (제5조)
WakeOnlyAfterReport == [][mode = "dreaming" /\ mode' = "awake" /\ ~Sailing' => phase = "report"]_vars

\* 경험이 쌓이고 결국 한가해지면, 잠들고 꿈을 반영한다
PressureIsDigested == (pressure = Pressure) ~> (pressure = 0)
StagedIsApplied    == staged ~> ~staged
=============================================================================
