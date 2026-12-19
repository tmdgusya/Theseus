------------------------------ MODULE Logbook ------------------------------
(***************************************************************************)
(* 항해일지: 배의 하루를 사람의 말로, 그러나 한 줄도 꾸미지 않고.         *)
(*                                                                         *)
(* 일지는 새 진실의 원천이 아니다. Ledger와 Canon의 기록(출처)을 사람의    *)
(* 말로 보여 주는 화면이다. 그래서                                         *)
(*   - 모든 항목은 실제로 있는 출처를 하나 이상 인용한다                   *)
(*   - 꿈에서 나온 출처를 인용한 항목은 꿈으로 표시된다                    *)
(*   - 함장(사용자)의 서명은 함장의 결정을 옮긴 항목에만 붙는다            *)
(*   - 틀린 항목은 지우거나 고치지 않고, 원본을 가리키는 정정을 덧붙인다  *)
(*   - 함장의 결정은 결국 모두 일지에 오른다                               *)
(* 서명과 꿈 표시는 엔진이 찍는다. 모델(Herald)은 문장만 쓴다.             *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxSrc, MaxLog

VARIABLES mode,   \* "awake" | "dreaming"
          src,    \* 출처의 기원: "waking" | "dream" | "captain"
          log     \* 일지 항목: [cites, signer, dream, corrects, watch]

vars == <<mode, src, log>>

Ids(s) == 1..Len(s)
IsDream(c) == \E s \in c : src[s] = "dream"
Watch == IF mode = "dreaming" THEN "night" ELSE "day"
Entry(c, sg, k) == [cites |-> c, signer |-> sg, dream |-> IsDream(c), corrects |-> k, watch |-> Watch]

TypeOK ==
  /\ mode \in {"awake", "dreaming"}
  /\ \A s \in Ids(src) : src[s] \in {"waking", "dream", "captain"}
  /\ \A i \in Ids(log) : log[i].signer \in {"crew", "captain"} /\ log[i].watch \in {"day", "night"}

Init == mode = "awake" /\ src = <<>> /\ log = <<>>

Sleep == mode = "awake" /\ mode' = "dreaming" /\ UNCHANGED <<src, log>>
Wake  == mode = "dreaming" /\ mode' = "awake" /\ UNCHANGED <<src, log>>

(* 기록이 생긴다. 깨어 있을 때는 실제 일과 함장의 결정, 잠들었을 때는 꿈 *)
Event ==
  /\ Len(src) < MaxSrc
  /\ \E o \in IF mode = "awake" THEN {"waking", "captain"} ELSE {"dream"} :
       src' = Append(src, o)
  /\ UNCHANGED <<mode, log>>

(* 항목 쓰기: 출처를 인용해야 한다. 함장 서명은 함장의 결정만 옮길 때 *)
Write ==
  /\ Len(log) < MaxLog
  /\ \E c \in (SUBSET Ids(src)) \ {{}}, sg \in {"crew", "captain"} :
       /\ sg = "captain" => \A s \in c : src[s] = "captain"
       /\ log' = Append(log, Entry(c, sg, 0))
  /\ UNCHANGED <<mode, src>>

(* 정정: 원본은 그대로 두고, 원본을 가리키는 새 항목을 덧붙인다 *)
Correct ==
  /\ Len(log) < MaxLog
  /\ \E i \in Ids(log), c \in (SUBSET Ids(src)) \ {{}} :
       log' = Append(log, Entry(c, "crew", i))
  /\ UNCHANGED <<mode, src>>

(* 함장의 결정은 반드시 옮겨 적는다 (일지 한도와 별도) *)
Cited == UNION {log[i].cites : i \in Ids(log)}
LogCaptain ==
  /\ \E s \in Ids(src) :
       /\ src[s] = "captain" /\ s \notin Cited
       /\ log' = Append(log, Entry({s}, "captain", 0))
  /\ UNCHANGED <<mode, src>>

Terminated == Len(src) = MaxSrc /\ UNCHANGED vars

Next == Sleep \/ Wake \/ Event \/ Write \/ Correct \/ LogCaptain \/ Terminated

Spec == Init /\ [][Next]_vars /\ WF_vars(LogCaptain)

-----------------------------------------------------------------------------
\* 출처 없는 항목은 없다
EveryEntryCited == \A i \in Ids(log) : log[i].cites /= {} /\ log[i].cites \subseteq Ids(src)

\* 꿈을 인용한 항목은 꿈으로 표시된다. 꿈이 현실 행세를 하지 않는다
DreamMarked == \A i \in Ids(log) : log[i].dream = IsDream(log[i].cites)

\* 함장의 서명은 위조되지 않는다
CaptainNotForged ==
  \A i \in Ids(log) : log[i].signer = "captain" => \A s \in log[i].cites : src[s] = "captain"

\* 정정은 앞선 항목을 가리킨다
CorrectionsPointBack == \A i \in Ids(log) : log[i].corrects < i

\* 일지는 지워지지도 고쳐지지도 않는다
LogAppendOnly == [][Len(log') >= Len(log) /\ \A i \in Ids(log) : log'[i] = log[i]]_vars

\* 함장의 결정은 결국 일지에 오른다
CaptainLogged ==
  \A s \in 1..MaxSrc : (s <= Len(src) /\ src[s] = "captain") ~> (s \in Cited)
=============================================================================
