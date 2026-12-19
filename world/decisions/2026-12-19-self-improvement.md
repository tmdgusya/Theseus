---
type: Decision
title: Theseus는 자기 자신을 개선한다, 용골만 빼고
description: 자기 개선(RSI)을 구조에 넣는다. 삭구는 관문을 통과하면 스스로, 선체는 주권식(기본)이나 사용자가 고른 YOLO식으로, 용골은 언제나 주권자만 바꾼다.
status: stable
tags: [rsi, self-improvement, governance]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T17:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T17:00:00Z"}
  - {by: "process:tlc", at: "2026-12-19T17:00:00Z"}
theseus:
  rationale: >
    테세우스의 배는 자기 판자를 갈아 끼우는 배다. Canon 거버넌스, Ledger, TLA+가 이미 자기 개선에 필요한 부품이다.
    선체(엔진 코드)를 잘못 바꾸면 이후의 모든 판단이 흔들리므로 처음에는 주권식으로 시작한다.
    사용자는 언제든 YOLO식(자동 반영)을 고를 수 있다. 평가 기준과 명세는 용골에 두어 보상 해킹을 막는다.
  alternatives:
    - 자기 개선 없음 — 같은 실수를 반복하고, 쓸수록 나아지는 배가 되지 못한다
    - 전부 자동 — 평가 기준과 명세까지 스스로 바꿀 수 있으면 기준을 낮추는 쪽으로 미끄러진다
    - 선체를 처음부터 YOLO로 강제 — 사용자가 고를 수 있게 하되 기본값은 주권식으로 둔다
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: produces, to: ../architecture/self-improvement.md}
---

# Theseus는 자기 자신을 개선한다, 용골만 빼고

## 결정

| 층 | 대상 | 반영 |
|---|---|---|
| 삭구 Rigging | 역할 프롬프트, host API 설명, 절차 라이브러리 | 관문 통과 시 자동 |
| 선체 Hull | 엔진 코드, 정책, 새 host 함수 | **주권식(기본)**: 관문 + Petition 승인 · **YOLO식(사용자 선택)**: 관문 통과 시 자동 |
| 용골 Keel | 헌장, TLA+ 명세, 평가 기준, 저널 의미론, 이 모드 설정 | 언제나 주권자 승인 |

- 선체 모드는 사용자가 설정(`self_improve.hull = "sovereign" | "auto"`)이나 TUI(`/improve hull auto`)로 언제든 바꾼다.
  처음부터 YOLO식으로 시작해도 된다. Theseus는 전환을 제안할 수만 있다.
- 헌장 [제8조 용골](../philosophy/charter.md#제8조--용골-keel)로 법이 되었고, [`spec/SelfImprove.tla`](../../spec/SelfImprove.tla)가 의미론을 정한다.

설계: [자기 개선](../architecture/self-improvement.md)
