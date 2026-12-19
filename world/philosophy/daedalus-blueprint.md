---
type: Principle
title: 다이달로스의 설계도 — 명세가 먼저다
description: 미궁은 설계자가 먼저 그렸다. Theseus의 핵심 프로토콜은 형식 명세(TLA+)로 먼저 존재하고, 기계가 검사한 성질만 약속한다.
status: stable
tags: [formal-methods, tla, verification]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  priority: foundation
  relations:
    - {rel: grounds, to: charter.md}
    - {rel: derived_from, to: ship-of-theseus.md}
    - {rel: derived_from, to: ariadnes-thread.md}
---

# 다이달로스의 설계도

미노스 왕의 미궁을 지은 것은 다이달로스였다. 아리아드네가 실을 건넬 수 있었던 것도, 미궁이 무작위가 아니라
**설계된 구조**였기 때문이다.

LLM 에이전트는 확률적이다. 무엇이든 그럴듯하게 말하고, 자신이 옳다고 확신하며 틀린다.
그래서 Theseus는 **확률적인 부품을 결정론적인 골격 위에 얹는다**. 골격은 말이 아니라 형식 명세로 정의되고,
그 명세는 사람이나 LLM이 아니라 **모델 체커가** 검사한다.

## 이 원리가 요구하는 것

1. **명세가 먼저다.** 루프, swarm 디스패치, Canon 거버넌스, Petition 정지·재개처럼 동시성이나 안전이 걸린 프로토콜은
   TLA+ 명세가 먼저 바뀌고, TLC 검사를 통과한 뒤에야 코드가 바뀐다. 명세 없는 프로토콜 변경은 없다.
2. **헌장은 불변식이다.** [헌장](charter.md)의 각 조항은 명세 안의 이름 있는 성질로 존재한다.
   조항 → 성질 → 구현 → 실행 trace까지 끊기지 않는 실이 이어진다([아리아드네의 실](ariadnes-thread.md)).
3. **구현은 명세를 따라야 한다.** Rust 이벤트 이름은 명세의 액션 이름과 같다. 실제 실행에서 나온 Ledger trace를
   명세에 비추어 검증한다(trace validation). 명세와 코드가 어긋나면 그것은 버그다.
4. **기계의 검증은 독립 검증이다.** 모델 체커가 통과시킨 명세에는 `verified: process:tlc`가 붙는다.
   LLM이 "맞다"고 말하는 것은 검증이 아니다.
5. **사용자 World에도 같은 도구를 준다.** 사용자 프로젝트에서 정확성이 중요한 부분(프로토콜, 상태 기계, 동시성)이 보이면,
   Theseus는 그것을 `Specification` 개념으로 형식화하자고 제안한다. 명세를 쓰고 검사하는 것은 Logician Crew가 맡는다.

## 경계

형식 명세가 모든 것을 증명하지는 않는다. 명세는 **모델의 한계 안에서** 검사되고(상태 공간 크기),
LLM 출력의 품질 자체는 명세 대상이 아니다. Theseus가 형식화하는 것은 **LLM을 감싸는 골격**이다.
