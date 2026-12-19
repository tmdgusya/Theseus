---
type: Design
title: Genesis와 경작 루프
description: 의도에서 World를 만드는 Genesis 절차와, World를 계속 가꾸는 7단계 경작 루프.
status: stable
tags: [loop, lifecycle, goals]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: depends_on, to: knowledge-store.md}
    - {rel: depends_on, to: crew-swarm.md}
---

# Genesis와 경작 루프

## Genesis — 세계 창조 (1회)

사용자의 첫 의도에서 World 번들을 만든다. 각 단계는 **대화**이고, 단계가 끝날 때마다 Canon에 쓴다.

| # | 단계 | Theseus가 묻는 것 | 산출 |
|---|---|---|---|
| 1 | **Intent** | 무엇을 이루고 싶은가? 왜 지금인가? | `world.md` 초안 |
| 2 | **Worldview** | 이 세계에는 누가, 무엇이 있는가? 어떤 힘(제약, 경쟁, 시간)이 작용하는가? | `ontology/kinds/*`, `atlas/*` 초안 |
| 3 | **Philosophy** | 무엇을 중시하는가? 두 가치가 충돌하면 무엇이 이기는가? 하지 않을 것은 무엇인가? | `Principle`, `Non-Goal`, `charter.md` |
| 4 | **Minotaur** | 이 일을 실패하게 만들 가장 큰 것은 무엇인가? | `risks/*` |
| 5 | **Vision & Thread** | 성공한 세계는 어떤 모습인가? 첫 Epoch과 첫 Voyage는 무엇인가? | Vision 확정, `thread/*` |
| 6 | **Ratify** | 사용자가 철학과 Vision을 검증한다 | `verified: human:*` → `stable` |

Theseus는 단계마다 **반론(steelman)**을 하나 이상 제시한다. 사용자가 미처 보지 못한 긴장을 드러내는 것이
세계관을 깊게 만드는 Theseus의 핵심 기여다.

## 경작 루프 — 지속 운영

```
   ┌──▶ 1 Sense ──▶ 2 Orient ──▶ 3 Chart ──▶ 4 Dispatch ──┐
   │                                                     ▼
   └─── 7 Report ◀── 6 Inscribe ◀── 5 Review ◀── (Crew runs)
```

| # | 단계 | 하는 일 | 주로 읽는 것 / 쓰는 것 |
|---|---|---|---|
| 1 | **Sense** | 새 이벤트 수집: 사용자 입력, Crew 완료, Canon 직접 편집, `stale_after` 만료, 외부 신호 | Ledger events |
| 2 | **Orient** | Index 재생성, 불변식 검사, 끊어진 실, `contradicts`, 오래된 지식 탐지 | Index violations |
| 3 | **Chart** | 목표 생성·수정: 진척 평가 → Voyage 제안·완료·폐기, Task 분해·우선순위 | Canon thread(proposed), Ledger tasks |
| 4 | **Dispatch** | 예산과 의존성을 보고 Task를 Crew에 배정, 병렬 실행 | Ledger runs |
| 5 | **Review** | Crew 산출물 검증. 다른 Crew(Auditor)가 교차 검토 | Ledger proposals |
| 6 | **Inscribe** | 승인된 Proposal을 Canon에 반영하고 `log.md`와 git 커밋 | Canon |
| 7 | **Report** | 사용자에게 보고. 결정이 필요한 것은 **Petition**으로 올린다 | TUI |

### 루프 구동

- **이벤트 기반**: Sense에 새 이벤트가 들어오면 한 바퀴 돈다.
- **Heartbeat**: 이벤트가 없어도 주기적으로 Orient와 Chart를 돌려 정체된 목표를 찾는다.
- **자율 수준**(사용자 설정):
  - `L0 Advisor`: Chart까지만 하고 모든 Dispatch에 승인을 받는다.
  - `L1 Pilot`: Voyage 안의 Task는 자율로 처리하고, 새 Voyage는 승인을 받는다.
  - `L2 Captain`: Voyage 생성까지 자율로 하고, Epoch, Philosophy, Vision은 승인을 받는다.
  - Philosophy와 Vision은 어떤 수준에서도 승인을 받는다([헌장 제1조](../philosophy/charter.md)).
- **밤(Dreaming)**: 경작 루프가 낮의 리듬이라면 [꿈](dreaming.md)은 밤의 리듬이다. 정해진 시각이나 한가할 때 잠들어, 낮의 경험을 Canon으로 옮기고 자기 개선안을 연습하고 다음 항해를 준비한다. 판자는 아무도 항해하지 않을 때만 간다.

### 목표가 계속 생겨나는 방식

- Voyage가 끝나면 **Retrospective**를 쓰고, 그 결과로 다음 Voyage 후보를 2~3개 제안한다.
- Observation이 Epoch의 measures에 영향을 주면 Epoch 수정안을 낸다.
- Risk의 likelihood나 impact가 커지면 그것을 `mitigates`하는 Voyage를 제안한다.
- Epoch 대부분이 막히거나 무의미해지면 Vision 재검토를 Petition으로 올린다.
