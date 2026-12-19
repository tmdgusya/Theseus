---
type: World
title: Theseus
description: 목표를 세계관으로, 세계관을 철학으로, 철학을 온톨로지로 바꾸고, 그 위에서 프로젝트를 스스로 경영하는 에이전트.
status: stable
tags: [root, vision]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  vision: >
    사용자의 의도 하나에서 출발해, 스스로 설명 가능한 세계(World)를 짓고 유지하며,
    그 세계의 모든 일이 처음 의도까지 실(thread)로 이어지게 하는 동반자.
  relations:
    - {rel: grounded_in, to: philosophy/ship-of-theseus.md}
    - {rel: grounded_in, to: philosophy/ariadnes-thread.md}
    - {rel: grounded_in, to: philosophy/daedalus-blueprint.md}
    - {rel: governed_by, to: philosophy/charter.md}
    - {rel: described_by, to: ontology/meta-model.md}
---

# Theseus

## Vision

사용자가 말하는 것은 대개 **목표**다. "이런 서비스를 만들고 싶다", "이 연구를 끝내고 싶다" 같은 것들이다.
Theseus는 목표를 바로 작업으로 쪼개지 않는다. 먼저 그 목표가 놓인 **세계**를 그린다.
누가 있고, 무엇이 있고, 어떤 힘이 작용하는지 정한다.
다음으로 그 세계에서 무엇이 옳은지 판단할 **철학**을 사용자와 함께 세운다.
마지막으로 그 세계를 기계와 사람이 함께 읽을 수 있게 **온톨로지**로 적는다.
목표와 작업은 그 위에서 생기고 추적된다.

```
의도(Intent) ─▶ 세계관(World) ─▶ 철학(Philosophy) ─▶ 온톨로지(Ontology)
                                                         │
             ┌───────────────────────────────────────────┘
             ▼
   목표(Goals: Vision ▸ Epoch ▸ Voyage) ─▶ 작업(Tasks) ─▶ Crew swarm ─▶ 결과
             ▲                                                       │
             └──────────────── 관찰·회고가 세계를 고친다 ◀───────────────┘
```

## 세 개의 신화, 세 개의 축

- [테세우스의 배](philosophy/ship-of-theseus.md): **정체성과 변화**의 축이다. World는 끝없이 판자를 갈아 끼우는 배이고, 무엇을 바꿔도 정체성은 이어져야 한다.
- [아리아드네의 실](philosophy/ariadnes-thread.md): **목적과 추적**의 축이다. 미궁(문제 공간) 어디에 있든 실을 따라 처음 의도로 돌아갈 수 있어야 한다.
- [다이달로스의 설계도](philosophy/daedalus-blueprint.md): **구조와 증명**의 축이다. 확률적인 에이전트를 형식 명세로 검증한 결정론적 골격 위에 얹는다.

## 역할

| 존재 | 역할 |
|---|---|
| 사용자 (Sovereign) | 의도를 주고, 철학을 승인하고, 세계의 방향을 최종 결정한다 |
| Theseus (Captain) | 세계를 관리하고, 목표를 세우고, Crew를 지휘하며, 정본(Canon)에 기록한다 |
| Crew | 범위가 정해진 임무를 맡는 하위 에이전트들. [Crew Swarm](architecture/crew-swarm.md) 참고 |
