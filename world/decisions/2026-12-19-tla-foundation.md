---
type: Decision
title: TLA+ 형식 명세를 근간으로 삼는다
description: 핵심 프로토콜은 TLA+로 먼저 명세하고 TLC로 검사한다. 헌장 조항은 명세의 불변식이 된다.
status: stable
tags: [formal-methods, tla]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "process:tlc", at: "2026-12-19T00:00:00Z"}
  - {by: "human:owner", at: "2026-12-19T12:00:00Z"}
theseus:
  rationale: >
    확률적인 LLM을 결정론적인 골격으로 감싸야 한다. 골격의 정확성은 말이나 테스트 몇 개로 보장할 수 없다.
    모델 체커는 동시성과 중단, 경합에서 생기는 반례를 사람보다 먼저 찾는다.
  alternatives:
    - 속성 기반 테스트만 사용 — 구현은 확인하지만 설계 자체의 결함은 늦게 발견한다
    - Coq/Lean 같은 정리 증명기 — 보장은 더 강하지만 비용이 너무 크다
  relations:
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: produces, to: ../architecture/formal-foundation.md}
---

# TLA+ 형식 명세를 근간으로 삼는다

사용자가 형식 기반을 Theseus의 근간으로 지정했다. [다이달로스의 설계도](../philosophy/daedalus-blueprint.md) 원리와 [헌장 제7조](../philosophy/charter.md)가 이 결정에서 나왔다.
적용 범위는 Theseus 자신과 사용자 World 둘 다다(사용자 확인). 사용자 프로젝트에서는 논리학자 Crew가 명세를 쓰고 TLC로 검사한다.
첫 두 명세(`AgentLoop`, `Canon`)는 TLC 검사를 통과했다. 일부러 넣은 버그 4종(mutation)도 모두 검출되었다.
