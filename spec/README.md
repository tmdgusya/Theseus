# spec/ — Theseus 형식 명세 (TLA+)

Theseus의 핵심 프로토콜은 **명세가 먼저다**([다이달로스의 설계도](../world/philosophy/daedalus-blueprint.md)).
코드보다 먼저 여기서 바뀌고, TLC로 검사를 통과해야 구현이 따라간다.

| 모듈 | 형식화하는 것 | 주요 성질 |
|---|---|---|
| [AgentLoop.tla](AgentLoop.tla) | `theseus-agent` 루프: turn, 병렬 tool, steering/follow-up, 중단, 예산 | `PairedBeforeRequest`, `AdjacentOrdered`, `AppendOnly`, `NoStartAfterAbort`, `NoLostMessages`, `Terminates` |
| [Canon.tla](Canon.tla) | Canon 거버넌스: Proposal → 승인 → Inscribe → 검증 (헌장 제1·3·4조) | `SovereignPhilosophy`, `StableIsIndependentlyVerified`, `NoDeletion`, `DeprecationIsFinal`, `OnlyInscribeWrites`, `EveryProposalResolved` |

```bash
./spec/check.sh      # 모든 .cfg 모델 체크. 실패하면 exit 1
```

## 규칙

- **액션 이름 = Rust 이벤트 이름.** `ToolExecutionStart`, `CommitResults`(TurnEnd) 등. Ledger 이벤트 trace를 명세에 비추어 검증하는 근거다.
- **성질에는 헌장 조항을 적는다.** 조항 → 불변식 → 코드로 이어지는 아리아드네의 실이다.
- **성질에 이빨이 있는지 확인한다.** 새 성질을 추가하면 일부러 버그를 넣은 변형(mutation)으로 TLC가 실제로 잡는지 확인한다.
  AgentLoop(steering을 결과보다 앞에 주입, 중단 뒤 tool 시작)과 Canon(update 뒤 검증 유지, Inscribe 재검사 생략) 변형은 모두 검출되었다.
