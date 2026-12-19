---
type: Design
title: Crew Swarm
description: Theseus(Captain)가 지휘하는 하위 에이전트들의 역할, 컨텍스트 범위, 쓰기 권한.
status: stable
tags: [agents, swarm, orchestration]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: part_of, to: cultivation-loop.md}
---

# Crew Swarm

## 원칙

- **Captain은 하나다.** Theseus만 Canon에 쓰고([헌장 제3·4조](../philosophy/charter.md)), Crew는 Proposal을 낸다.
- **Crew는 일회성이다.** 한 Task에 한 번 실행하고, 기억은 Canon과 Ledger에만 남긴다. 장기 개성이나 상태를 갖지 않는다.
- **컨텍스트는 실에서 나온다.** Crew에게 주는 컨텍스트 = Task + `serves` 경로의 목표들 + 관련 Principle + 관련 개념(Index 검색).
  Crew는 항상 **왜 이 일을 하는지** 알고 시작한다.
- **검증은 독립적이다.** 만든 Crew와 검토하는 Crew는 다르다. 가능하면 모델도 다르게 한다.

## 기본 역할

| 역할 | 하는 일 | 읽기 | 제안(쓰기) |
|---|---|---|---|
| **Cartographer** | 온톨로지 관리: Kind 정의, 중복·모순 정리, 인스턴스 정리 | ontology, atlas | Kind, 인스턴스, `contradicts` 해소 |
| **Scout** | 조사: 웹, 코드베이스, 문서 탐색 | 필요 범위 | Observation (sources 필수) |
| **Shipwright** | 구현: 코드, 문서, 산출물 제작 | Task 관련 범위 | Artifact, 작업 결과 |
| **Navigator** | 계획: 목표 분해, 의존성, 우선순위 | thread, risks | Goal(proposed), Task 분해안 |
| **Auditor** | 검증: 산출물 검토, 테스트, 헌장 위반 확인 | 검토 대상 + charter | 검토 판정, Observation |
| **Logician** | 형식화: 프로토콜과 상태 기계를 TLA+로 명세하고 TLC 실행, 반례 분석 | 대상 Decision·Kind + specs | Specification, 반례 → Observation·Risk |
| **Herald** | 보고: 사용자에게 보낼 요약, Petition 작성 | Ledger events, 변경분 | 보고문 |

World는 `crew/*.md`(type: `Crew Role`)로 역할을 추가하거나 덮어쓸 수 있다. 예를 들어 연구 World에는 `Reviewer #2`를 둘 수 있다.

## Swarm 실행

```
Navigator ── Task DAG ──▶ Dispatcher (예산·의존성·동시성 한도)
                               │
                ┌──────────────┼──────────────┐
                ▼              ▼              ▼
             Scout ×N     Shipwright ×M   Cartographer
                │              │              │
                └────── proposals ────────────┘
                               ▼
                            Auditor ──▶ Captain Inscribe
```

- 동시 실행 수, Task별 재시도 횟수, Voyage 예산은 Ledger `budget`으로 제한한다([헌장 제6조](../philosophy/charter.md)).
- 실패한 Task는 원인을 Observation으로 남기고, Navigator가 다시 계획한다. 같은 실패가 반복되면 Petition으로 올린다.
- Crew 실행은 provider-agnostic [Harness Engine](harness-engine.md) 위에서 이루어진다. 역할은 모델 alias로만 모델을 지정한다.
