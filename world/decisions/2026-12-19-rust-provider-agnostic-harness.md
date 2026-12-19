---
type: Decision
title: Rust로, provider-agnostic 하네스를 직접 만든다
description: 구현 언어는 Rust. LLM 접근은 특정 벤더에 묶이지 않는 자체 Harness Engine(pi 계열 구조)을 통해서만 한다.
status: stable
tags: [rust, harness, llm, provider-agnostic]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  rationale: >
    Theseus의 본질은 루프, 검증, 추적 같은 오케스트레이션이다. 하네스가 곧 제품이다.
    헌장의 불변식(Proposal 전용 쓰기, 승인 게이트, 예산)을 루프 안에서 강제하려면 루프를 직접 쥐어야 한다.
    World는 몇 년을 사는 배이므로, 특정 모델 벤더에 정체성을 맡길 수 없다. 모델도 갈아 끼우는 판자다.
  alternatives:
    - 특정 벤더 SDK/에이전트 프레임워크 위에 구축 — 빠르지만 루프 통제권과 벤더 독립성을 함께 잃는다
    - 기존 TS 하네스(pi)를 그대로 사용 — 설계는 훌륭하지만, Rust 단일 바이너리 데몬과 swarm·헌장 게이트를 1급으로 넣기 어렵다. 구조를 참고하는 것으로 충분하다
    - 범용 Rust LLM crate 하나에 의존 — 이벤트 모델, 핸드오프, 비용 추적이 Theseus의 요구와 다를 때 우회로가 생긴다
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: produces, to: ../architecture/harness-engine.md}
---

# Rust로, provider-agnostic 하네스를 직접 만든다

- **언어**: Rust (tokio). TUI는 ratatui.
- **LLM 접근**: 자체 [Harness Engine](../architecture/harness-engine.md). [pi](https://github.com/badlogic/pi-mono)의 층 구조를 참고한다.
  provider는 어댑터일 뿐이고 Anthropic, OpenAI, Google, OpenRouter 계열, 로컬(Ollama, llama.cpp, vLLM)을 같은 자격으로 다룬다.
- **모델도 판자다** ([테세우스의 배](../philosophy/ship-of-theseus.md)): 같은 세션 안에서도 모델을 바꿀 수 있어야 하고,
  어떤 벤더가 사라져도 World와 그 기록(transcript 포함)은 계속 읽히고 이어져야 한다.
- **루프는 우리 손에**: 헌장 게이트, 예산, Proposal 전용 쓰기는 하네스 hook으로 강제한다([헌장](../philosophy/charter.md)).

[열린 질문](../open-questions.md)의 Q1이 이 결정으로 해소되었다.
