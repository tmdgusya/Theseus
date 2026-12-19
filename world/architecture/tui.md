---
type: Design
title: TUI
description: 사용자가 Theseus와 대화하며 세계관을 보고 다듬는 터미널 인터페이스.
status: draft
tags: [tui, ux]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
theseus:
  relations:
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: depends_on, to: knowledge-store.md}
---

# TUI

TUI의 목적은 두 가지다. 사용자가 **세계관이 자라는 모습을 볼 수 있게** 하고, **함께 구상할 수 있게** 하는 것이다.

## 레이아웃

```
┌ Theseus ─ world: acme-saas ─ L1 Pilot ─ budget 42% ───────────────────────┐
│ [1]World  [2]Thread  [3]Deck  [4]Log                       ⚑ 2 petitions │
├─────────────────────────────┬─────────────────────────────────────────────┤
│ ▾ Philosophy                │ Goal: 첫 유료 고객 10곳 확보                  │
│   ● 단순함이 기능 수보다 우선  │ horizon: epoch   state: active   due: 03-31 │
│   ● 사용자 데이터는 사용자 것  │                                             │
│ ▾ Thread                    │ serves  ▲ Vision: 소규모 팀의 운영 자동화     │
│   ◆ Vision                  │ embodies ● 단순함이 기능 수보다 우선           │
│   ├ ◇ Epoch: 첫 유료 10곳 ◀ │ threatened_by ☠ 온보딩 이탈률              │
│   │ ├ ○ Voyage: 온보딩 개편  │                                             │
│   │ └ ○ Voyage: 가격 실험    │ measures  paying_customers  3 / 10  ▓▓▓░░░░ │
│   └ ◇ Epoch: …              │                                             │
│ ▸ Ontology (14 kinds)       │ Crew  Scout×2 running · Shipwright×1 review │
├─────────────────────────────┴─────────────────────────────────────────────┤
│ theseus › 온보딩 개편 Voyage에서 이탈 원인 조사를 Scout 둘에게 맡겼습니다.     │
│           가격 실험은 '단순함' 원칙과 충돌하는 안이 있어 Petition을 올렸어요.   │
│ you ›  _                                                                  │
└───────────────────────────────────────────────────────────────────────────┘
```

## 뷰

| 뷰 | 보여주는 것 |
|---|---|
| **World** | Philosophy, Ontology(Kind 트리, 인스턴스), 개념 상세와 관계. 개념 사이를 관계로 이동한다 |
| **Thread** | Vision ▸ Epoch ▸ Voyage 트리, 진척, 끊어진 실, Risk 표시 |
| **Deck** | Ledger: 실행 중인 Crew, Task 큐, Proposal 검토 대기, 예산 |
| **Log** | 이벤트 타임라인과 Canon 변경 기록. git diff를 판자 교체로 보여준다 |
| **Console** | 하단 상시 대화창. 자연어로 구상하고 명령한다 |

## 상호작용

- **Petition**(⚑): Theseus가 사용자 결정을 요청한 것. 승인, 거절, 수정, 토론 중 하나로 응답한다. 철학 변경은 항상 Petition으로 온다.
- **Proposal 검토**: Canon 변경안을 diff로 보고 승인하거나 거절한다. 사용자의 승인은 `verified: human:*`로 기록된다.
- **슬래시 명령**: `/genesis`, `/goal`, `/why <concept>`(실을 따라 근거 표시), `/history <concept>`(판자 교체 기록), `/autonomy L0|L1|L2`, `/reindex`
- 사용자가 에디터로 Canon을 직접 고쳐도 된다. Theseus는 Sense 단계에서 변경을 감지해 반영한다.
