---
type: Design
title: TUI
description: 사용자가 Theseus와 대화하며 세계관을 보고 다듬는 터미널 인터페이스.
status: stable
tags: [tui, ux]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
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
| **일지** | [항해일지](logbook.md): 당직별(☀ 낮 · ☾ 밤) 항목. 인용에서 `Enter`로 `theseus why` 사슬을 펼친다. Canon 변경 기록과 git diff(판자 교체)도 여기서 본다 |
| **Console** | 하단 상시 대화창. 자연어로 구상하고 명령한다 |

## 상호작용

- **Petition**(⚑): Theseus가 사용자 결정을 요청한 것. 승인, 거절, 수정, 토론 중 하나로 응답한다. 철학 변경은 항상 Petition으로 온다.
- **Proposal 검토**: Canon 변경안을 diff로 보고 승인하거나 거절한다. 사용자의 승인은 `verified: human:*`로 기록된다.
- **슬래시 명령**: `/genesis`, `/goal`, `/why <concept>`(실을 따라 근거 표시), `/history <concept>`(판자 교체 기록), `/autonomy L0|L1|L2`, `/reindex`
- 사용자가 에디터로 Canon을 직접 고쳐도 된다. Theseus는 Sense 단계에서 변경을 감지해 반영한다.

## 시각 정체성: 달을 가르는 검은 돛

시안: [docs/tui.html](../../docs/tui.html)

TUI의 얼굴은 수평선에 반쯤 잠긴 거대한 달 앞을 지나는 갤리선이다. 장엄함은 대비, 크기, 느림에서 나온다.

- **배는 끝까지 검다.** 배는 중간 톤 없는 실루엣으로 그리고, 달과 달빛 반사 앞에서 형태만으로 읽혀야 한다. 유일한 색은 돛의 미궁 문양이다(붉은 실).
- **밝기 필드 하나, 렌더러 넷.** 장면은 좌표마다 밝기 0~1을 돌려주는 순수 함수다. 렌더러가 그 밝기를 글자로 바꾼다.
  - 점자 `⣿`: 2×4점과 정렬 디더링을 쓴다. 출항 화면의 기본값이다.
  - 블록 `▀▄░▒▓█`: 반 칸 해상도다. 헤더와 작은 화면에 쓴다.
  - 명암 아스키 `@%#*+=-:.`: 유니코드가 없는 환경용이다.
  - 실루엣 `█`: 두 값만 쓴다.
- **색은 셋.** 배경, 잉크, 붉은 실(Thread). 팔레트는 Aegean(기본), Labyrinth, Minotaur, Ariadne(밝은 터미널), Athena 다섯 가지이고 World마다 고를 수 있다.
- **상태도 같은 문법을 쓴다.** █ active · ▒ review · ░ done/idle. 진척과 예산 막대도 블록 농도로 그린다.
- **움직임.** 달빛 물결, 별, 노만 움직이고 초당 10프레임을 넘지 않는다. `ui.motion = false`이면 정지 화면을 그린다.
- **Genesis는 배를 짓는 과정이다.** 세계 창조 대화가 한 단계 끝날 때마다 배의 한 부분이 지어진다. 의도 → 선체, 세계관 → 노와 방패, 철학 → 돛대, 미노타우로스 → 뱃머리의 눈, Vision → 돛 순서이고, 비준하면 달이 차오르고 문양에 불이 켜진다.
- **구현.** `theseus-tui::art` 모듈이 같은 필드 함수와 렌더러를 Rust로 구현해 ratatui `Buffer`에 직접 쓴다. truecolor가 없으면 256색으로 근사한다. 화면이 80×24보다 작으면 출항 화면을 건너뛴다.
