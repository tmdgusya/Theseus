---
type: Ontology
title: 메타 모델
description: 모든 World가 공유하는 핵심 타입들과, World마다 도메인 타입을 정의하는 Kind 메커니즘.
status: stable
tags: [ontology, types, schema]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: uses, to: relations.md}
---

# 메타 모델

OKF에는 정해진 `type` 목록이 없다. Theseus는 아래 **핵심 타입**을 예약해서 쓰고,
도메인 타입은 World마다 **Kind** 문서로 정의한다.

## 1. 핵심 타입 (Core Types)

모든 World에 존재하는 타입이다. 세 층으로 나뉜다.

### 정체성 층 — 거의 바뀌지 않음

| type | 의미 | 주요 `theseus:` 필드 |
|---|---|---|
| `World` | World의 루트. 번들당 하나 | `vision` |
| `Principle` | 가치, 공리, 판단 기준 | `priority` (충돌 시 우선순위) |
| `Charter` | Principle에서 나온 검사 가능한 규칙 | — |
| `Non-Goal` | 명시적으로 하지 않을 것 | — |

### 지식 층 — 세계를 기술

| type | 의미 | 주요 `theseus:` 필드 |
|---|---|---|
| `Kind` | 도메인 클래스 정의 (예: "Customer", "Paper") | `properties`, `extends` |
| *(Kind 이름)* | Kind의 인스턴스. `type: Customer`처럼 쓴다 | Kind가 정의한 properties |
| `Observation` | 관찰된 사실, 조사 결과, 측정값 | `confidence`, `observed_at` |
| `Decision` | 선택과 그 이유 (ADR) | `alternatives`, `rationale` |
| `Risk` | 미노타우로스: 목표를 위협하는 것 | `likelihood`, `impact` |
| `Artifact` | 외부 산출물 (코드, 문서, 배포물). OKF `resource`로 가리킨다 | — |
| `Specification` | 형식 명세 (TLA+). `resource`는 `.tla` 파일을 가리킨다. TLC를 통과하면 `verified: process:tlc` | `properties`, `model` (상수) |

### 항해 층 — 목표와 실행

| type | 의미 | 주요 `theseus:` 필드 |
|---|---|---|
| `Goal` | 목표. `horizon`으로 층위를 구분한다 | `horizon`, `state`, `measures`, `due` |
| `Retrospective` | Voyage나 Epoch를 마친 뒤의 회고 | `outcome` |
| `Crew Role` | Crew 역할 정의 | `capabilities`, `reads`, `writes` |
| `Procedure` | 성공한 스크립트를 승격한 절차. 스크립트에서 host 함수처럼 부른다(삭구) | `signature`, `grade`, `derived_from_runs`, `eval` |
| `Logbook` | 봉인된 하루의 항해일지. 당직별 항목, 모든 항목은 출처를 인용 | `date`, `watches`, `sealed_at` |
| `Dream` | 꿈 한 번의 기록이자 아침 보고서. 소화한 경험, 새 지식, 반영 대기, 끊긴 일 | `window`, `spent`, `digested_runs`, `outcome` |
| `Improvement` | Theseus 자신에 대한 변경. 층(`rigging · hull · keel`)과 관문 결과를 가진다 | `layer`, `gates`, `metrics_before`, `metrics_after`, `motivated_by`(실제 실행), `practice_evidence`(공상), `gate_evidence`(시험 실행) |

`Goal.horizon` ∈ `vision | epoch | voyage`
`Goal.state` ∈ `proposed | active | blocked | review | done | abandoned`

> **Task는 Canon 타입이 아니다.** 작업은 자주 바뀌는 운영 상태라서 Ledger(SQLite)에 둔다.
> Task가 끝나 세계에 의미 있는 결과를 남기면, 그 결과가 Observation, Decision, Artifact 형태로 Canon에 들어간다.
> 자세한 내용은 [지식 저장소](../architecture/knowledge-store.md)에 있다.

## 2. Kind — 도메인 온톨로지 확장

사용자 World의 도메인 개념은 `Kind` 문서로 정의한다. 클래스 자체가 하나의 개념 문서인 셈이다.

```markdown
---
type: Kind
title: Customer
description: 서비스에 돈을 지불하는 조직
theseus:
  extends: ontology/kinds/organization.md
  properties:
    - {name: plan, range: "enum(free, pro, enterprise)", required: true}
    - {name: arr, range: number}
  relations:
    - {rel: part_of, to: ontology/domain.md}
---
```

인스턴스는 `type: Customer`로 선언한다. Theseus는 Index를 만들 때 `type`과 Kind의 `title`을 맞춰 보고,
`properties` 제약을 검사해서 위반 사항을 Observation(경고)으로 남긴다.

## 3. 설계 판단

- **OWL을 정본으로 쓰지 않는다.** Canon은 사람이 읽고 고치는 Markdown이다.
  형식 추론이 필요해지면 Index 단계에서 RDF/SHACL로 투영한다. 정본과 추론 엔진을 분리하는 것이다.
- **타입 수를 늘리기보다 Kind를 늘린다.** 핵심 타입은 Theseus의 행동(루프, 검증, 추적)이 의존하는 것만 둔다.
