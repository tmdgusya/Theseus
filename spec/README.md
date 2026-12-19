# spec/ — Theseus 형식 명세 (TLA+)

Theseus의 핵심 프로토콜은 **명세가 먼저다**([다이달로스의 설계도](../world/philosophy/daedalus-blueprint.md)).
코드보다 먼저 여기서 바뀌고, TLC로 검사를 통과해야 구현이 따라간다.

| 모듈 | 형식화하는 것 | 주요 성질 |
|---|---|---|
| [AgentLoop.tla](AgentLoop.tla) | `theseus-loop` 루프: turn, 결과 짝, steering/follow-up, 중단, 예산 | `PairedBeforeRequest`, `AdjacentOrdered`, `AppendOnly`, `NoStartAfterAbort`, `NoLostMessages`, `Terminates` |
| [Journal.tla](Journal.tla) | code mode durable 실행: 의도 커밋 → 효과 → 결과 커밋, 크래시 후 재생, 주권자 대기(park) | `OnceAtMostOnce`, `IntentBeforeEffect`, `ReplayConsistent`, `RetryableNeverInterrupted`, `ParkHasNoEffect`, `JournalAppendOnly`, `Terminates` |
| [Logbook.tla](Logbook.tla) | 항해일지: 인용, 꿈 표시, 서명, 정정 | `EveryEntryCited`, `DreamMarked`, `CaptainNotForged`, `CorrectionsPointBack`, `LogAppendOnly`, `CaptainLogged` |
| [Fantasy.tla](Fantasy.tla) | 공상 과제와 계보: 실행의 기원, 닻, 받아들이기, 관문 근거 | `AnchorIsReal`, `DreamNeverConsolidated`, `AdmittedDiscriminates`, `AttemptOnlyAdmitted`, `FantasyNeverGates`, `MotivatedByReality`, `AppliedIsTraceable`, `LineageAppendOnly` |
| [Dreaming.tla](Dreaming.tla) | 꿈: 언제 잠들고 깨는가, 꿈의 단계와 예산, 판자 교체 시점 | `SailingMeansAwake`, `NoSwapWhileSailing`, `DreamWithinBudget`, `WakeOnlyAfterReport`, `PressureIsDigested`, `StagedIsApplied` |
| [SelfImprove.tla](SelfImprove.tla) | 자기 개선: 삭구는 관문으로, 선체는 주권식/YOLO식, 용골은 주권자만 (헌장 제8조) | `KeelOnlyBySovereign`, `HullSovereignWhileGuarded`, `GatesBeforeApply`, `ModeOnlyByHuman`, `ChangesAppendOnly`, `RegressionHealed` |
| [Canon.tla](Canon.tla) | Canon 거버넌스: Proposal → 승인 → Inscribe → 검증 (헌장 제1·3·4조) | `SovereignPhilosophy`, `StableIsIndependentlyVerified`, `NoDeletion`, `DeprecationIsFinal`, `OnlyInscribeWrites`, `EveryProposalResolved` |

```bash
./spec/check.sh      # 모든 .cfg 모델 체크. 실패하면 exit 1
```

## 규칙

- **액션 이름 = Rust 이벤트 이름.** `ToolExecutionStart`, `CommitResults`(TurnEnd) 등. Ledger 이벤트 trace를 명세에 비추어 검증하는 근거다.
- **성질에는 헌장 조항을 적는다.** 조항 → 불변식 → 코드로 이어지는 아리아드네의 실이다.
- **성질에 이빨이 있는지 확인한다.** 새 성질을 추가하면 일부러 버그를 넣은 변형(mutation)으로 TLC가 실제로 잡는지 확인한다.
  AgentLoop(steering을 결과보다 앞에 주입, 중단 뒤 tool 시작), Canon(update 뒤 검증 유지, Inscribe 재검사 생략), Journal(once 재실행, 의도 없이 효과, 재생 중 재실행, safe에 중단 던지기), SelfImprove(주권식에서 승인 없이 선체 반영, 용골을 선체처럼 취급, 관문 생략, 스스로 모드 전환, 되돌림 제거), Dreaming(항해 중 잠들기, 사용자가 와도 안 물러나기, 항해 중 판자 교체, 예산 무시, 보고 없이 깨기, 반영 공정성 제거), Fantasy(공상에 닻 내리기, 꿈 되새김, 판정기 검사 생략, 연습을 관문 근거로, 공상만의 동기, 미승인 과제 풀기, 닻 고쳐 쓰기, 관문 없는 반영), Logbook(인용 없이 쓰기, 꿈 표시 숨기기, 함장 서명 위조, 제자리 수정, 미래를 가리키는 정정, 함장 결정 기록 의무 제거) 변형은 모두 검출되었다.
