---
type: Design
title: 최상위 아키텍처
description: 세 원리(배·실·설계도)에서 도출한 Theseus의 일곱 층 구조와 다섯 설계 법칙.
status: stable
tags: [architecture, overview]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: governed_by, to: ../philosophy/charter.md}
    - {rel: has_part, to: harness-engine.md}
    - {rel: has_part, to: knowledge-store.md}
    - {rel: has_part, to: cultivation-loop.md}
    - {rel: has_part, to: crew-swarm.md}
    - {rel: has_part, to: formal-foundation.md}
    - {rel: has_part, to: tui.md}
---

# 최상위 아키텍처

시각화는 [`docs/architecture.html`](../../docs/architecture.html)에 있다. 원리로 설명할 수 없는 구성 요소는 두지 않는다.

## 일곱 층

| 층 | 무엇 | 실 (추적 단위) | 판자 (교체 가능한 것) | 상세 |
|---|---|---|---|---|
| 갑판 Bridge | 사용자, TUI, print·json·rpc 모드 | 의도 | 클라이언트 | [tui](tui.md) |
| 헌법 Constitution | 철학 → 헌장 → Policy hook + TLA+ 불변식 | Vision ← Principle | Petition으로만 개정 | [charter](../philosophy/charter.md) |
| 선장 Captain | 경작 루프 7단계, 결정론적 Rust 상태 기계 | Epoch ▸ Voyage | 주기, 자율 수준 | [cultivation-loop](cultivation-loop.md) |
| 선원 Crew | Dispatcher + 역할(항해사, 정찰, 조선공, 지도제작, 논리학자, 감사관, 전령) | Task | 역할 문서 | [crew-swarm](crew-swarm.md) |
| 하네스 Harness | `theseus-loop`(code mode 루프) + `theseus-script`·`theseus-host`(저널을 거치는 host API) + `theseus-ai`(provider-agnostic) | Run (세션 트리의 가지) | 모델, provider | [harness-engine](harness-engine.md) |
| 기억 Memory | Canon(OKF+git) · Index(파생) · Ledger(SQLite) | Event, log.md, git commit | 삭제 없이 `superseded_by` | [knowledge-store](knowledge-store.md) |
| 설계도 Blueprint | `spec/*.tla`, TLC, trace 검증 | Invariant | 명세가 먼저 바뀐다 | [formal-foundation](formal-foundation.md) |

## 다섯 법칙

1. **결정론적 골격, 확률적 판단.** 제어 흐름은 검증된 Rust 상태 기계가 쥐고, LLM은 정해진 판단 지점(Chart, Crew run, Review)에서만 호출한다.
2. **쓰기 경로는 하나.** Canon은 Captain의 Inscribe로만 바뀐다. Crew에게는 `canon.propose`만 있다.
3. **모든 것은 이벤트.** TUI, Ledger, trace 검증이 하나의 이벤트 스트림을 구독한다. 이벤트 이름은 명세의 액션 이름과 같다.
4. **모델은 판자.** 위층은 alias로만 모델을 부른다. provider는 어댑터다.
5. **명세가 먼저.** 프로토콜 변경은 `spec/*.tla` → TLC → mutation 확인 → 구현 순서로만 일어난다.

## 층 사이의 핵심 경로

- **승인**: 사용자 → (Petition) → 철학. Philosophy를 바꾸는 유일한 길이다.
- **강제**: 헌장 → Policy hook → host 호출마다 `before_effect`, turn마다 `prepare_request` / `finish_turn`.
- **실행**: Captain.Dispatch → Dispatcher → AgentSpec → `theseus-loop` → `theseus-ai` → provider. 모델의 행동은 스크립트로 오고, host 호출은 저널을 거친다.
- **기록**: Crew → Ledger(proposals) → Captain.Review → **Inscribe → Canon** (유일한 쓰기 경로) → Index 재생성.
- **증명**: Ledger events → trace 검증 → `spec/*.tla`.
