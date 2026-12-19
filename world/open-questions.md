---
type: Open Questions
title: 열린 질문
description: 세계관 단계에서 아직 결정하지 않은 것들. 구현 단계로 넘어가기 전에 답해야 한다.
status: draft
tags: [decisions-pending]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
---

# 열린 질문

| # | 질문 | 현재 기울기 |
|---|---|---|
| Q1 | **구현 언어와 LLM 백엔드.** TUI(Rust + ratatui / Go + Bubble Tea / Python + Textual)와 Crew 실행 엔진(Claude Agent SDK 등)을 무엇으로 할까? | Python + Textual + Claude Agent SDK가 가장 빠르게 반복할 수 있다. 바이너리 하나로 배포하려면 Rust나 Go |
| Q2 | **World 하나 = git 저장소 하나인가?** 사용자 프로젝트 코드 저장소 안의 `world/`에 둘까, 별도 저장소로 둘까? | 둘 다 지원하고, 기본은 프로젝트 저장소 안의 `world/` |
| Q3 | **형식 추론 도입 시점.** OWL/SHACL 투영을 언제 붙일까? | 처음에는 넣지 않는다. Kind 제약 검사를 자체 구현으로 충분히 할 수 있는지 먼저 확인 |
| Q4 | **여러 World 사이의 관계.** World끼리 개념을 공유하거나 참조할 수 있어야 하는가? (예: 개인 철학 World를 모든 프로젝트가 상속) | 흥미롭다. 상위 Philosophy 번들을 `extends`하는 모델 |
| Q5 | **Theseus 자신의 철학도 진화하는가?** 이 `world/` 번들을 Theseus 런타임이 읽어서 자기 헌장으로 삼을 것인가? | 그렇다. 헌장을 코드에 하드코딩하지 않고 이 번들에서 로드한다 |
| Q6 | **OKF 버전 추종.** 0.3 이후 spec이 바뀌면(예: 타입 있는 링크가 표준화되면) `theseus.relations`를 어떻게 옮길까? | 확장 키를 네임스페이스로 격리해 두었으므로 마이그레이션 스크립트로 처리 |
