---
type: Decision
title: 공상 과제는 현실에 닻을 내리고, 꿈은 지식이 되지 않는다
description: 공상 과제는 실제 실행에 닻을 내리고 기계 판정기와 함께 태어난다. 실행의 기원(waking/dream/gate)은 엔진이 찍고, 되새김·관문·개선 동기에는 꿈이 들어가지 못한다.
status: stable
tags: [dreaming, fantasy, lineage, tracing]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T19:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T19:30:00Z"}
  - {by: "process:tlc", at: "2026-12-19T19:00:00Z"}
theseus:
  rationale: >
    사용자가 가장 중요하게 여기는 것은 Tracing이다. 자기를 고치는 시스템의 계보는 형식상 이어지는 것만으로는 부족하고, 끝까지 따라갔을 때 현실에 닿아야 한다.
    철학팀(배·실·설계도·비판자) 네 명이 독립적으로 같은 결론에 이르렀다: 꿈의 실행이 실제 경험으로 둔갑하는 것이 가장 큰 위험이다.
  alternatives:
    - 공상 과제를 자유롭게 생성하고 모델이 채점 — 잣대가 모델과 함께 바뀌고 근친교배를 막을 수 없다
    - 공상 과제를 쓰지 않음 — 실제 실패가 드문 영역은 연습할 수 없다
  relations:
    - {rel: extends, to: 2026-12-19-dreaming.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: produces, to: ../architecture/fantasy-tasks.md}
---

# 공상 과제는 현실에 닻을 내리고, 꿈은 지식이 되지 않는다

- 실행의 기원(`waking | dream | gate`)은 엔진이 찍고 용골이 지킨다.
- 모든 공상은 실제 실행에 닻을 내리고, 변별력이 확인된 기계 판정기와 함께 태어난다.
- 되새김, 관문 근거, 개선 동기에는 꿈이 들어가지 못한다. 공상은 연습의 증거일 뿐이다.
- 모든 실행은 `plank_set`을 기록하고, `theseus why`가 행동에서 Vision까지 거슬러 오른다.
- 의미론: [`spec/Fantasy.tla`](../../spec/Fantasy.tla). 설계: [공상 과제와 계보](../architecture/fantasy-tasks.md).
