---
type: Design
title: 형식 기반 (TLA+)
description: Theseus의 핵심 프로토콜을 TLA+로 먼저 명세하고 TLC로 검사하며, 구현 trace를 명세에 비추어 검증하는 방법.
status: stable
tags: [formal-methods, tla, tlc, verification]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: depends_on, to: harness-engine.md}
---

# 형식 기반 (TLA+)

[다이달로스의 설계도](../philosophy/daedalus-blueprint.md)를 구현하는 방법이다. 명세는 저장소 루트의 [`spec/`](../../spec/README.md)에 있다.

## 1. 명세 카탈로그

| 모듈 | 형식화 대상 | 헌장 | 상태 |
|---|---|---|---|
| `AgentLoop.tla` | `theseus-loop` 루프 (turn, 결과 짝, steering, 중단, 예산) | 3·5·6조 | ✅ TLC 통과 (기본 모델 2,462 상태, 확장 모델 519,282 상태) |
| `Journal.tla` | code mode durable 실행: 의도 → 효과 → 결과, 크래시 후 재생, park | 1·3·4·5·6조 | ✅ TLC 통과 (17,821 상태, 변형 4개 검출) |
| `Logbook.tla` | 항해일지: 출처 인용, 꿈 표시, 함장 서명 위조 금지, 정정은 덧붙이기, 함장 결정 기록 | 1·2·3·5조 | ✅ TLC 통과 (1,612,416 상태, 변형 6개 검출) |
| `Fantasy.tla` | 공상 과제와 계보: 실제 닻, 꿈은 지식·관문·동기가 되지 않음, 판정기 변별력, 계보 불변 | 2·4·8조 | ✅ TLC 통과 (659,749 상태, 변형 8개 검출) |
| `Dreaming.tla` | 꿈: 잠드는 조건, 사용자·Crew 우선, 예산, 보고, 항해 중 판자 교체 금지 | 1·5·6·8조 | ✅ TLC 통과 (1,078 상태, 변형 6개 검출) |
| `SelfImprove.tla` | 자기 개선: 삭구·선체·용골, 관문, 선체 모드, 퇴행 되돌림 | 1·3·4·7·8조 | ✅ TLC 통과 (104,120 상태, 변형 5개 검출) |
| `Canon.tla` | Proposal → 승인 → Inscribe → 검증 | 1·3·4조 | ✅ TLC 통과 (113,940 상태) |
| `Thread.tla` | 목표 그래프: 고아 금지, 상위가 deprecated되면 하위는 review로 전파 | 2조 | 예정 |
| `Dispatch.tla` | swarm: DAG 의존성, 동시성 한도, provider fallback, 재시도 | 6조 | 예정 |
| `Petition.tla` | 승인 대기 정지·재개, 크래시 복구, 응답 유실 금지 | 1조 | 예정 |
| `Ledger.tla` | 이벤트 영속화 barrier, 크래시 뒤 재실행 없음 (YOLO에서 특히 중요) | 3·5조 | 예정 |

## 2. 작업 흐름 — 명세가 먼저

```
 변경 아이디어
     │
     ▼
 ① spec/*.tla 수정 ──▶ ② ./spec/check.sh (TLC) ──실패──▶ 반례(trace)를 읽고 ①로
     │ 통과
     ▼
 ③ mutation 확인: 새 성질에 일부러 버그를 넣어 TLC가 잡는지 확인
     ▼
 ④ Rust 구현 (액션 이름 = 이벤트 이름)
     ▼
 ⑤ trace validation: 테스트와 실제 실행의 Ledger 이벤트 열을 명세에 비추어 검사
```

- CI에서 `spec/check.sh`가 실패하면 머지할 수 없다.
- 반례 trace는 그대로 Rust 회귀 테스트가 된다(mock provider로 같은 이벤트 열을 재생).

## 3. 명세와 코드 잇기

| 명세 | Rust |
|---|---|
| 액션 `ToolExecutionStart(i)` | `AgentEvent::ToolExecutionStart { call_id }` |
| 액션 `CommitResults` | `AgentEvent::TurnEnd` (결과 배치 커밋) |
| 변수 `transcript` | 세션 트리의 현재 가지 |
| 불변식 `NoLostMessages` | 테스트 단언 + 런타임 debug assertion |

**Trace validation**: Ledger `events` 테이블은 명세 액션 열과 같은 형태다.
기록된 trace를 TLC 입력으로 바꿔서 그 trace가 명세의 행동인지 검사한다(명세를 trace에 묶는 별도의 `*Trace.tla` 모듈 사용).
실제 provider와 실제 tool이 섞인 환경에서도 구현이 명세에서 벗어나지 않았음을 확인하는 방법이다.

## 4. 사용자 World에서의 형식 기반

- 온톨로지에 `Specification` 핵심 타입이 있다. `resource`는 `.tla` 파일을 가리키고, `theseus.properties`에 성질 목록을 둔다.
  관계 `formalizes`로 대상 개념(Decision, Kind, Charter)을 가리킨다.
- **Logician Crew**가 사용자 프로젝트의 프로토콜과 상태 기계를 명세로 옮기고 TLC를 돌린다.
  통과하면 `verified: [{by: "process:tlc", at: …}]`가 붙는다. 이것은 독립 검증으로 인정된다([헌장 제4조](../philosophy/charter.md)).
- 반례가 나오면 Logician은 그것을 `Observation`(type) + `Risk`로 Canon에 제안한다. 모델이 찾은 미노타우로스다.

## 5. 도구

- TLC(tla2tools.jar, Java 17+): 기본 모델 체커. 지금 사용 중이다.
- Apalache(심볼릭, SMT 기반): 상태 공간이 큰 명세나 귀납적 불변식 증명에 쓸 후보다.
- Quint: TLA 기반의 현대적 문법이다. LLM이 쓰기 쉬운지 평가할 후보다([열린 질문 F1](../open-questions.md)).
