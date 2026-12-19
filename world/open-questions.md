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
| ~~Q1~~ | ~~구현 언어와 LLM 백엔드~~ | **해소**: Rust + provider-agnostic 자체 하네스 → [결정](decisions/2026-12-19-rust-provider-agnostic-harness.md) |
| Q2 | **World 하나 = git 저장소 하나인가?** 사용자 프로젝트 코드 저장소 안의 `world/`에 둘까, 별도 저장소로 둘까? | 둘 다 지원하고, 기본은 프로젝트 저장소 안의 `world/` |
| Q3 | **형식 추론 도입 시점.** OWL/SHACL 투영을 언제 붙일까? | 처음에는 넣지 않는다. Kind 제약 검사를 자체 구현으로 충분히 할 수 있는지 먼저 확인 |
| Q4 | **여러 World 사이의 관계.** World끼리 개념을 공유하거나 참조할 수 있어야 하는가? (예: 개인 철학 World를 모든 프로젝트가 상속) | 흥미롭다. 상위 Philosophy 번들을 `extends`하는 모델 |
| Q5 | **Theseus 자신의 철학도 진화하는가?** 이 `world/` 번들을 Theseus 런타임이 읽어서 자기 헌장으로 삼을 것인가? | 그렇다. 헌장을 코드에 하드코딩하지 않고 이 번들에서 로드한다 |
| Q6 | **OKF 버전 추종.** 0.3 이후 spec이 바뀌면(예: 타입 있는 링크가 표준화되면) `theseus.relations`를 어떻게 옮길까? | 확장 키를 네임스페이스로 격리해 두었으므로 마이그레이션 스크립트로 처리 |

## Harness Engine

| # | 질문 | 현재 기울기 |
|---|---|---|
| H1 | **첫 Api 어댑터 범위.** 어떤 와이어 프로토콜부터 구현할까? | `openai-completions`(호환 엔드포인트와 로컬 모델 대부분)와 `anthropic-messages`. 다음은 `openai-responses`, `google-generative-ai` |
| ~~H2~~ | ~~샌드박스~~ | **해소**: YOLO → [결정](decisions/2026-12-19-yolo-execution.md) |
| H3 | **Captain 세션 수명.** 사용자와의 대화 세션이 길어질 때 컨텍스트를 어떻게 관리할까? | 에피소드형: 경작 루프 한 바퀴마다 Canon에서 새로 브리핑하고, 대화 세션은 요약 엔트리를 남기며 새 가지로 넘어간다. Canon이 기억이므로 긴 컨텍스트에 기대지 않는다 |
| H4 | **프로세스 구조.** TUI와 코어를 한 프로세스로 둘까, 데몬과 클라이언트로 나눌까? | 처음에는 한 프로세스. 이벤트가 serde이므로 `rpc` 모드로 언제든 분리할 수 있다 |
| H6 | **host API 표면.** 첫 판에 어떤 이름공간과 함수를 넣을까? 출력 한도는 얼마로 할까? | `fs`, `sh`, `memo`, `report`부터. 출력은 약 8k 토큰에서 자르고 전문은 Ledger 참조로 준다 |
| R1 | **평가 세트의 첫 판.** 무엇으로 시작할까? | Theseus 저장소 자체의 과제(문서 검증, 명세 검사, 작은 기능 구현)와 사용자가 확인한 과거 실행 |
| R2 | **퇴행 판정.** 어떤 지표가 얼마나 떨어지면 되돌릴까? | 평가 점수의 신뢰 구간 하한이 이전보다 낮거나 실패율이 오르면. 비용만 늘어난 경우는 Petition |
| H5 | **모델 카탈로그 출처.** 번들 카탈로그를 무엇에서 생성할까? | models.dev 같은 공개 메타데이터와 수동 오버라이드 |

## 형식 기반

| # | 질문 | 현재 기울기 |
|---|---|---|
| F1 | **명세 언어.** TLA+ 원문으로 갈까, Quint(TLA 기반 현대 문법)를 함께 쓸까? 특히 Logician(LLM)이 쓰는 사용자 World 명세에 무엇이 나은가? | Theseus 코어는 TLA+로 쓴다. 사용자 World 쪽은 Logician 품질을 직접 비교한 뒤 정한다 |
| F2 | **Trace validation 방식.** Ledger 이벤트를 TLC에 어떻게 먹일까? | 이벤트 JSON을 `*Trace.tla` 상수로 생성해서 TLC로 검사. CI에서는 테스트 trace 전부, 운영에서는 샘플링 |
| F3 | **Apalache 도입 시점.** | 상태 폭발로 TLC가 버거워지는 명세(Dispatch 등)가 생길 때 |
| F4 | **동시 host 호출의 재생.** `Promise.all`로 동시에 나간 호출을, 순번(호출 순서)과 도착 순서를 함께 저널에 남겨 재생하는 규칙이 결정론을 지키는가? | `Journal.tla`를 동시 호출로 확장해 검증한 뒤 구현한다 |
