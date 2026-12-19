---
type: Decision
title: 엔진은 Rust로 새로 짓고, code mode만 둔다
description: 에이전트 엔진은 기존 프레임워크를 감싸지 않고 Rust로 직접 짓는다. 모델이 쓰는 도구는 TypeScript 스크립트를 실행하는 run 하나뿐이고, 모든 능력은 스크립트 안의 host API로 부른다. 크래시 복구는 호출 저널 재생으로 한다.
status: stable
tags: [harness, engine, codemode, durable, rust]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T16:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T16:00:00Z"}
theseus:
  rationale: >
    스크립트는 계획을 드러낸 기록이고(실), 호출 저널은 정체성을 잇는 판자 교체 기록이며(배),
    도구 하나와 저널로 줄어든 루프는 TLA+로 끝까지 증명할 수 있다(설계도).
    도구가 하나라 provider 방언에 덜 묶이고, 큰 중간 결과가 컨텍스트로 들어오지 않는다.
    YOLO이므로 code mode의 약점(코드 블록 단위 승인)이 우리에게는 문제가 되지 않는다.
  alternatives:
    - pi-durable을 감싸기 — 커밋 단위 영속화와 "의도 → 효과 → 결과" 규율은 훌륭하다. 하지만 Node 프로세스가 따로 필요하고, 마이너 버전마다 저장 포맷이 바뀔 수 있으며, Ledger가 둘로 갈라지고, 상태 기계가 우리 명세 밖에 있다. 아이디어만 가져온다
    - Rust 기성 엔진(Rig, Goose, codex-rs) — Rig는 provider 라이브러리, Goose와 Codex는 완성품이다. 헌장 hook과 저널을 1급으로 넣을 자리가 없다
    - 전통적인 tool-call 루프 — 도구마다 왕복이 생기고 중간 결과가 전부 컨텍스트로 들어온다. 루프가 도구 수만큼 복잡해진다
    - 직접 호출과 code mode 혼합 — 두 실행 경로를 명세하고 검증해야 한다. 한두 번 호출하는 작업도 한 줄짜리 스크립트로 충분하다
  sources:
    - https://stacktoheap.com/blog/2026/10/05/pi-durable/
    - https://learn.microsoft.com/en-us/agent-framework/agents/code-act
    - https://developers.cloudflare.com/agents/tools/codemode/durable-runtime/
    - https://github.com/hyperlight-dev/hyperlight-js
  relations:
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: extends, to: 2026-12-19-rust-provider-agnostic-harness.md}
    - {rel: produces, to: ../architecture/harness-engine.md}
---

# 엔진은 Rust로 새로 짓고, code mode만 둔다

## 결정

1. **새로 짓는다.** 엔진은 Rust로 직접 구현한다. [pi-durable](https://stacktoheap.com/blog/2026/10/05/pi-durable/)의 커밋 모델, Microsoft CodeAct의 단일 도구, Cloudflare Code Mode의 durable 재생에서는 아이디어만 가져온다.
2. **code mode만 둔다.** 모델에게 보이는 도구는 `run(code)` 하나다. 모든 능력(Canon, 파일, 셸, 웹, Petition, 보고)은 스크립트 안에서 부르는 **host API**다.
3. **스크립트는 TypeScript다.** 타입을 벗겨서 QuickJS(`rquickjs`)로 같은 프로세스 안에서 실행한다. 격리가 더 필요해지면 `ScriptRuntime` trait 뒤에서 [hyperlight-js](https://github.com/hyperlight-dev/hyperlight-js)로 바꾼다.
4. **크래시 복구는 저널 재생으로 한다.**
   - 모든 host 호출은 "의도 커밋 → 효과 → 결과 커밋"을 거친다.
   - 재개는 같은 스크립트를 처음부터 다시 돌린다. 결과가 있는 호출은 기록을 돌려준다.
   - 의미론은 [`spec/Journal.tla`](../../spec/Journal.tla)가 정의한다.

## 결과

- 루프는 도구 하나짜리 루프가 된다. 기존 [`AgentLoop.tla`](../../spec/AgentLoop.tla)는 도구 수와 상관없이 성립하므로 그대로 유지하고, 그 아래에 `Journal.tla`가 붙는다.
- 정책 hook은 "도구 호출 전"이 아니라 **host 호출마다** 걸린다. CodeAct처럼 코드 블록 단위로 뭉개지지 않는다.
- 사용자는 큰 모델을 쓸 것이므로, 도구 호출이 약한 모델을 위한 대체 경로는 두지 않는다.

설계: [Harness Engine](../architecture/harness-engine.md)
