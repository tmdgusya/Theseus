---
type: Design
title: Harness Engine
description: Theseus의 근간. provider-agnostic LLM 층 위에 code mode만 있는 루프를 두고, 모든 능력을 저널을 거치는 host API로 제공하는 Rust 엔진.
status: draft
tags: [harness, rust, llm, agent-loop, provider-agnostic, codemode, durable]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T16:00:00Z"}
theseus:
  relations:
    - {rel: derived_from, to: ../decisions/2026-12-19-rust-provider-agnostic-harness.md}
    - {rel: derived_from, to: ../decisions/2026-12-19-codemode-engine.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: depends_on, to: knowledge-store.md}
    - {rel: part_of, to: crew-swarm.md}
---

# Harness Engine

모델은 생각하고, 스크립트는 계획을 드러내고, 저널은 일어난 일을 기억한다.

## 0. 철학에서 도출한 설계 규칙

엔진의 모든 규칙은 세 원리와 헌장에서 나온다. 규칙마다 그것을 지키는 장치를 함께 적는다.

| 원리 | 엔진 규칙 | 장치 |
|---|---|---|
| [테세우스의 배](../philosophy/ship-of-theseus.md) | 모델, provider, 스크립트 런타임은 갈아 끼우는 판자다. 정체성은 기록이 잇는다 | `theseus-ai` alias, `ScriptRuntime` trait, append-only transcript와 저널 |
| | 고치지 않고 덧붙인다 | 커밋된 메시지와 저널 항목은 불변이다. 재시도와 분기는 새 가지로 남긴다 |
| [아리아드네의 실](../philosophy/ariadnes-thread.md) | 계획은 보이게 한다 | 모델의 행동은 언제나 **스크립트**다. 스크립트가 곧 계획의 기록이다 |
| | 모든 행동은 실에 매달린다 | Execution은 Run → Task → Voyage에 매달리고, 모든 host 호출은 순번(seq)을 가진다 |
| | 실은 모델에게도 보인다 | `canon.why(id)`로 Vision까지의 경로를, `thread.task()`로 지금 섬기는 목표를 읽는다 |
| [다이달로스의 설계도](../philosophy/daedalus-blueprint.md) | 의미론은 명세가 정한다 | 루프는 [`AgentLoop.tla`](../../spec/AgentLoop.tla), durable 실행은 [`Journal.tla`](../../spec/Journal.tla) |
| | 이벤트 이름은 명세의 액션 이름이다 | `JournalIntent`, `JournalEffect`, `JournalOutcome`, `JournalReplay`, … |
| | 결정론적 골격, 확률적 판단 | 판단은 모델과 `model.ask`만 한다. 재생, 정책, 예산은 결정론적 코드다 |

헌장 조항은 host API의 모양으로 드러난다.

| 조항 | host API 규칙 |
|---|---|
| 제1조 주권 | 철학과 Vision에 닿는 변경은 `petition.ask`로만 한다. 이 호출은 실행을 **내리고**(park) 사용자의 답이 저널에 들어오면 재생으로 이어진다 |
| 제2조 실 | 고아 실행은 없다. Execution은 Task 없이 만들어지지 않는다. 하위 작업은 `thread.propose`로 등록하고 Navigator가 띄운다 |
| 제3조 판자 | Canon 쓰기 API는 없다. `canon.propose`만 있다 |
| 제4조 출처 | 모든 host 호출은 저널에 남는다(누가, 어떤 스크립트의 몇 번째 호출로, 무엇을). Proposal에는 execution과 seq가 출처로 붙는다 |
| 제5조 정직 | 실행은 `report({status})`로만 끝난다. 상태는 `done · partial · blocked · failed` 넷 중 하나다. 오류는 데이터로 돌아오고 숨겨지지 않는다 |
| 제6조 절제 | YOLO: 효과를 묻지 않는다. 대신 **효과 전에 의도를 커밋**하고, 비멱등 효과는 크래시가 나도 두 번 일어나지 않는다. 예산은 host 호출과 turn마다 확인한다 |
| 제7조 형식 | 저널 재생 의미론은 TLC로 검증한 성질을 따른다(§4.6) |

## 1. Crate 구조

```
crates/
├── theseus-ai        # ≈ pi-ai          provider-agnostic LLM 층
├── theseus-loop      # code mode 루프: 도구는 run 하나
├── theseus-script    # 스크립트 런타임: TS 타입 제거, QuickJS, 결정론 shim, 자원 한도
├── theseus-host      # host API: 능력 구현과 효과 등급, .d.ts 생성
├── theseus-ledger    # SQLite: 세션 트리, executions, journal, tasks, runs, budget
├── theseus-canon     # OKF 번들 파싱·검증·쓰기, git
├── theseus-crew      # 역할 → 에이전트, 헌장 정책, swarm dispatcher
├── theseus-captain   # 경작 루프 상태 기계 (결정론적 골격)
├── theseus-tui       # ratatui 클라이언트
└── theseus           # 바이너리: interactive / print·json / rpc 모드
```

```
theseus(bin) ─▶ captain ─▶ crew ─▶ loop ─▶ ai
                  │          │       └───▶ script ◀── host ──▶ canon
                  └──────────┴───────────────────────────────▶ ledger
        tui ──(이벤트 구독 / RPC)──▶ captain
```

`theseus-ai`, `theseus-loop`, `theseus-script`는 Theseus를 모르는 범용 라이브러리로 유지한다.
Theseus다운 능력은 전부 `theseus-host`에 있다.

---

## 2. `theseus-ai` — provider-agnostic LLM 층

### 2.1 세 개념의 분리: Api / Provider / Model

| 개념 | 정의 | 예 |
|---|---|---|
| **Api** | 와이어 프로토콜 구현. HTTP 요청 생성과 SSE 파싱 | `anthropic-messages`, `openai-responses`, `openai-completions`, `google-generative-ai` |
| **Provider** | 런타임 단위. 모델 카탈로그, 인증, base URL을 소유하고 모델마다 Api를 고른다 | `anthropic`, `openai`, `openrouter`, `ollama`, `groq`, 사용자 정의 |
| **Model** | 메타데이터 레코드 | 아래 참고 |

`openai-completions` 하나로 OpenRouter, Groq, xAI, Ollama, llama.cpp, vLLM 같은 호환 엔드포인트 대부분을 덮는다.
새 provider를 붙이는 일은 대개 **설정 파일 한 조각**으로 끝나고, 새 Api를 구현하는 일은 드물다.

```rust
pub struct Model {
    pub id: String,                 // provider 내부 ID
    pub provider: ProviderId,
    pub api: ApiId,
    pub name: String,
    pub base_url: Option<Url>,
    pub input: Modalities,          // text | image | pdf ...
    pub reasoning: ReasoningSupport,// 지원하는 ThinkingLevel 집합
    pub context_window: u32,
    pub max_output: u32,
    pub cost: Cost,                 // input/output/cache_read/cache_write per MTok
    pub compat: Compat,             // strict tool schema, 캐시 방식, 병렬 tool, 시스템 메시지 위치 등의 차이
}
```

- **카탈로그**: 빌드할 때 번들한 JSON(models.dev 같은 공개 메타데이터에서 생성)에 사용자 `~/.config/theseus/models.toml` 오버라이드를 겹친다. `refresh()`로 동적 provider(Ollama의 `/api/tags` 등)를 갱신한다.
- **Model alias**: Theseus 위층은 구체 모델 ID 대신 alias로 말한다(`captain`, `deep`, `fast`, `cheap`, `vision`).
  alias → `provider/model` 매핑은 설정에 있다. 벤더를 바꾸는 데 필요한 것은 설정 한 줄이다.

### 2.2 통합 메시지 모델

```rust
pub enum Message {
    User      { content: Vec<UserContent>, ts: Timestamp },
    Assistant (AssistantMessage),
    ToolResult{ call_id: ToolCallId, tool: String, content: Vec<UserContent>,
                is_error: bool, ts: Timestamp },
}

pub enum AssistantContent {
    Text     { text: String, meta: Option<ProviderMeta> },
    Thinking { text: String, meta: Option<ProviderMeta> }, // 요약일 수도, 빈 문자열일 수도 있음
    ToolCall { id: ToolCallId, name: String, arguments: serde_json::Value,
               meta: Option<ProviderMeta> },
}

pub struct AssistantMessage {
    pub content: Vec<AssistantContent>,
    pub stop_reason: StopReason,   // Stop | Length | ToolUse | Refusal | Error | Aborted
    pub error: Option<String>,
    pub usage: Usage,              // 정규화된 토큰 + 계산된 비용
    pub model: ModelRef,           // 이 메시지를 만든 provider/model/api
    pub response_id: Option<String>,
}

/// provider가 다시 돌려받기를 요구하는 불투명 데이터(서명된 thinking, encrypted reasoning 등).
pub struct ProviderMeta { pub api: ApiId, pub model: String, pub blob: serde_json::Value }
```

`Context { system: Vec<SystemBlock>, messages: Vec<Message>, tools: Vec<ToolSpec> }`가 요청의 전부다.
Context는 순수 데이터이고 serde로 직렬화할 수 있으므로, 세션 저장·재생·핸드오프가 모두 이 위에서 이루어진다.

### 2.3 통합 스트림 이벤트

pi의 이벤트 모델을 따른다. 블록은 서로 섞여 들어오므로 `index`가 조인 키다.

```rust
pub enum StreamEvent {
    Start,
    TextStart{index}, TextDelta{index, delta}, TextEnd{index, text},
    ThinkingStart{index}, ThinkingDelta{index, delta}, ThinkingEnd{index, text},
    ToolCallStart{index, id, name},
    ToolCallDelta{index, delta, partial_args: Value},  // 최선 노력 부분 파싱, 최소 {}
    ToolCallEnd{index, call},                         // 아직 스키마 검증 전
    Done{reason, message: AssistantMessage},
    Error{reason: ErrorReason /* Error | Aborted */, partial: AssistantMessage},
}
```

- 순서 보장: `Start → … → Done` 또는 `Start → … → Error`. 요청을 준비하다 실패하면 `Error` 하나만 온다.
- 취소는 `tokio_util::sync::CancellationToken`으로 한다. 중단하면 지금까지의 부분 콘텐츠와 함께 `Aborted`로 끝난다.
- API 함수는 `fn stream(&self, model, ctx, opts, cancel) -> impl Stream<Item = StreamEvent>` 하나다. 편의 함수 `complete()`는 스트림을 끝까지 모은다.

### 2.4 정규화된 옵션과 capability

| 통합 옵션 | 의미 | Api별 번역 (어댑터 책임) |
|---|---|---|
| `thinking: ThinkingLevel` | `Off·Minimal·Low·Medium·High·XHigh·Max` | effort, reasoning_effort, thinking budget 같은 provider 방언 |
| `cache: CachePolicy` | 안정적인 접두부에 캐시 힌트 | 명시적 breakpoint / 자동 캐시 / prompt cache key / 미지원 시 무시 |
| `max_output`, `stop` | — | 그대로 |
| `tool_strict` | 스키마를 엄격하게 지키도록 요청 | `compat`이 지원할 때만 |

**규칙: 지원하지 않는 옵션은 조용히 무시하지 않는다.** 대신 `Warning` 이벤트를 남긴다.
예를 들어 비전을 지원하지 않는 모델에 이미지를 보내면 경고와 함께 이미지를 빼고 보낸다.
provider 고유 옵션은 `opts.extra: Map<ApiId, Value>`로 그대로 통과시킨다(탈출구).

### 2.5 Tool 정의와 검증

- `ToolSpec { name, description, parameters: JsonSchema }`. Rust 타입에서는 `schemars` derive로 스키마를 만든다.
- `validate_tool_call(spec, call)`은 느슨한 강제 변환(`"3"`→3, 단일값→배열)을 한 뒤 JSON Schema로 검증한다. 실패하면 에러 목록을 담은 `ToolResult{is_error: true}`를 만들어 모델이 다시 시도하게 한다.

### 2.6 크로스-provider 핸드오프 (판자 교체)

모델을 바꿔도 transcript는 그대로다. 요청을 만들 때 Api 어댑터가 **대상 모델에 맞게 투영**한다.

| 블록 | 같은 api+model | 다른 모델 |
|---|---|---|
| `Thinking` + `meta` | `meta.blob`을 바이트 단위로 그대로 재전송 | 텍스트가 있으면 `<thinking>` 태그로 감싼 Text로, 없으면 생략 |
| `ToolCall.id` | 그대로 | 대상 Api의 ID 형식 규칙에 맞게 결정론적으로 재매핑 |
| 이미지 | 그대로 | 대상이 비전을 지원하지 않으면 `[image omitted]` 텍스트와 경고 |

**append-only transcript 불변식**: 이미 보낸 메시지는 절대 고치지 않는다. 일부 provider는 대화 앞부분이 바뀌면
서명된 reasoning을 무효로 처리하거나 거부한다. 따라서 수정은 언제나 **새 메시지 추가**로 한다(판자 원칙과 같다).
캐시 적중률도 이 불변식에 달려 있다.

### 2.7 인증, 사용량, 비용

- 인증은 provider가 소유한다. 순서: `CredentialStore`(OS keyring) → 환경 변수 → ambient(로컬 provider는 인증 없음). OAuth 구독형 provider도 같은 trait로 붙인다.
- `Usage { input, output, cache_read, cache_write, cost: Cost, cost_source: Reported | Estimated }`.
  provider가 비용을 보고하면 그것을 쓰고, 아니면 카탈로그 단가로 추정한다. 예산 hook은 이 값을 쓴다.
- 재시도: 429와 5xx는 지수 백오프로 재시도한다. `retry-after` 헤더를 따른다.
  **provider fallback**(같은 alias의 다음 후보)은 이 층이 아니라 위층(`theseus-crew`)의 정책이다.

---

## 3. `theseus-loop` — 도구가 하나인 루프

### 3.1 모델이 보는 것

```
system   헌장 요약 · 역할 문서 · host API 선언(.d.ts) · 출력 규약
tools    run(code: string)            ← 이것 하나
messages transcript (append-only)
```

host API 선언은 `theseus-host`의 Rust 정의에서 생성한다. 시스템 프롬프트의 이 접두부는 모든 Crew가 공유하므로 캐시가 잘 맞는다.
Task 브리핑(Task, `serves` 경로, 관련 Principle)은 첫 user 메시지로 준다.

### 3.2 Turn

```
turn:
  transform_context(messages)            # hook: 가지치기, 요약 엔트리
  prepare_request(ctx)                   # hook: 예산 확인, 모델 교체
  ai.stream(...)  ──events──▶ subscribers
  run(code) 없음 ─▶ 대화형이면 응답 끝. Crew면 "report로 끝내라"는 SystemNote 후 다음 turn
  run(code) 있음 ─▶ Execution 생성 ─▶ 스크립트 실행 (§4)
                    ─▶ ToolResult { return 값, console 출력(잘림), 오류(데이터) }
  report() 호출됨 ─▶ run 종료
  steering 큐 ─▶ 다음 turn 앞에 주입
  finish_turn (hook: continue | end)
```

- 한 assistant 메시지에 `run`이 여러 개 오면 호출 순서대로 차례로 실행한다. 병렬은 스크립트 안에서 `Promise.all`로 한다.
- 스크립트의 큰 중간 결과는 스크립트 변수에 머문다. 모델에게 돌아가는 것은 `return` 값과 출력뿐이다.
  출력이 한도를 넘으면 잘라서 돌려주고, 전문은 Ledger에 두고 참조만 준다.
- 루프 의미론(turn, 결과 짝, steering, 중단, 예산)은 [`AgentLoop.tla`](../../spec/AgentLoop.tla) 그대로다. 그 명세는 도구가 몇 개든 성립한다.

### 3.3 이벤트

루프: `AgentStart · AgentEnd · TurnStart · TurnEnd · MessageStart · MessageUpdate · MessageEnd · ToolExecutionStart · ToolExecutionEnd`

실행: `ExecutionStart · JournalIntent · JournalEffect · JournalOutcome · JournalReplay · JournalInterrupted · ExecutionParked · ExecutionEnd · ExecutionDiverged`

모든 이벤트는 serde enum이고 `tokio::sync::broadcast`로 퍼진다. **Ledger 구독자는 barrier다.** 커밋이 끝나기 전에는 다음 효과를 내지 않는다.

### 3.4 Transcript와 세션 트리

- `AgentMessage = Llm(Message) | System(SystemNote) | Custom(..)`. 시스템 지시 변경도 transcript에 덧붙이는 메시지로 표현한다.
- 세션은 부모 포인터를 가진 엔트리의 append-only 트리다(Ledger `session_entries`). 되감기, 다른 모델로 재시도, 분기는 새 가지를 다는 일이다.
- 사용자는 큰 모델을 쓴다. 도구 호출이 약한 모델을 위한 대체 경로(코드 블록 파싱 등)는 두지 않는다.

---

## 4. `theseus-script` + `theseus-host` — 스크립트와 저널

### 4.1 실행 파이프라인

```
code(TS) ─▶ 타입 제거(oxc) ─▶ QuickJS 컨텍스트(새로)
          ─▶ 결정론 shim 설치 ─▶ host API 바인딩 ─▶ 실행 ─▶ return / report / 오류
```

- **런타임**: `rquickjs`. 실행마다 새 Runtime. 메모리 한도, 스택 한도, 인터럽트로 시간 한도를 건다.
  격리가 더 필요해지면 `ScriptRuntime` trait 뒤에서 `hyperlight-js`(마이크로 VM 속 QuickJS)로 바꾼다.
- **YOLO**: 샌드박스는 권한을 막는 장치가 아니다. 실행 매체일 뿐이다. 능력은 host API로 들어오고, host API는 사용자 권한으로 실행된다.
- **결정론 shim**: `Date.now`, `new Date()`, `Math.random`, `crypto.getRandomValues`는 저널을 거치는 host 호출로 바꾼다.
  타이머는 `sleep()` host 호출뿐이다. `fetch`, `require`, `process`는 없다. 그래서 같은 스크립트와 같은 저널은 같은 실행을 만든다.
- **실행 사이 상태**: 인터프리터 상태는 실행이 끝나면 버린다. 이어 가야 할 값은 `memo`에 둔다. 상태는 전부 Ledger에 있다.

### 4.2 host API

모델이 보는 선언의 골격이다. 함수마다 **효과 등급**이 붙는다(§4.3).

```ts
declare const canon: {
  read(id: ConceptId): Promise<Concept>;                              // pure
  search(q: string, o?: { kind?: string; limit?: number }): Promise<Hit[]>; // pure
  related(id: ConceptId, rel?: Rel): Promise<Edge[]>;                 // pure
  why(id: ConceptId): Promise<ThreadPath>;                            // pure  실을 따라 Vision까지
  history(id: ConceptId): Promise<Plank[]>;                           // pure  판자 교체 기록
  propose(change: Change, rationale: string): Promise<ProposalId>;    // safe  쓰기는 없다
};
declare const thread: {
  task(): Promise<Task>;                                              // pure  지금 섬기는 Task와 경로
  propose(task: NewTask): Promise<TaskId>;                            // safe  하위 작업 등록
};
declare const fs: {
  read(path: string): Promise<string>;                                // pure
  list(glob: string): Promise<string[]>;                              // pure
  write(path: string, text: string): Promise<void>;                   // safe
  edit(path: string, edits: Edit[]): Promise<void>;                   // once
};
declare function sh(cmd: string, o?: { cwd?: string; timeout?: number; idempotent?: boolean }): Promise<ShResult>; // once (idempotent면 safe)
declare const web: {
  fetch(url: string): Promise<Page>;                                  // pure
  search(q: string): Promise<Hit[]>;                                  // pure
};
declare const model: {
  ask<T>(alias: Alias, prompt: string, schema?: JsonSchema): Promise<T>; // pure  도구 없는 판단 호출
};
declare const memo: { get<T>(k: string): Promise<T | undefined>; set(k: string, v: unknown): Promise<void> }; // pure / safe
declare const budget: { remaining(): Promise<Budget> };              // pure
declare const petition: { ask(p: Petition): Promise<Answer> };       // park  주권자의 결정
declare const log: {                                                  // safe  항해일지
  write(e: { kind: "position" | "event" | "decision" | "weather" | "note";
           text: string; cites: Ref[] }): Promise<EntryId>;   // 출처 없으면 거절
  correct(of: EntryId, e: { text: string; cites: Ref[] }): Promise<EntryId>;  // 원본은 그대로
};
declare function report(r: { status: "done" | "partial" | "blocked" | "failed";
                             summary: string; evidence?: Ref[] }): never; // 실행 종결
```

역할에 따라 바인딩되는 이름공간이 다르다(Scout는 `fs.write`와 `sh`가 없다 등). 바인딩되지 않은 이름은 선언에도 나타나지 않는다.

`model.ask`는 Crew가 아니라 도구 없는 판단 한 번이다. 목록을 돌며 싼 모델로 분류할 때처럼 스크립트 안에서 판단이 필요할 때 쓴다.
Crew가 Crew를 직접 부르지는 않는다. 하위 작업은 `thread.propose`로 남기고 Dispatcher가 띄운다.

### 4.3 효과 등급과 저널

모든 host 호출은 다음 순서를 따른다.

```
seq 배정 ─▶ before_effect(정책) ─▶ JournalIntent 커밋 ─▶ 효과 ─▶ JournalOutcome 커밋 ─▶ 스크립트에 결과
```

| 등급 | 뜻 | 재개할 때 의도만 있고 결과가 없으면 |
|---|---|---|
| `pure` | 읽기 | 다시 실행한다 |
| `safe` | 멱등 효과 (같은 키로 두 번 해도 같다) | 다시 실행한다. 멱등 키는 `(execution_id, seq)` |
| `once` | 비멱등 외부 효과 | **다시 하지 않는다.** 스크립트에 `Interrupted` 오류를 던진다. 상태를 확인하고 다시 할지는 모델이 판단한다 |
| `park` | 주권자의 답을 기다린다 | 실행을 내린다. 답이 저널에 커밋되면 재생으로 이어진다 |

Ledger 테이블:

```sql
executions(id, run_id, turn, code, code_hash, status, started_at, ended_at,
           origin,      -- waking | dream | gate. 엔진이 찍고 모델은 쓸 수 없다
           plank_set)   -- 이 실행이 쓴 판자 벡터(삭구·절차 버전, 바이너리 sha). theseus why의 출발점
journal(execution_id, seq, fn, args_hash, grade, state /* intent|done */, result, at,
        PRIMARY KEY (execution_id, seq))
```

### 4.4 재개와 재생

1. 프로세스가 다시 뜨면 `running`이나 `parked`(답 도착)인 Execution을 찾는다.
2. 같은 `code`를 새 런타임에서 처음부터 돌린다.
3. host 호출이 나올 때마다 같은 seq의 저널을 본다.
   - 결과가 있으면 효과 없이 기록을 돌려준다(`JournalReplay`).
   - 의도만 있으면 등급표대로 처리한다.
   - 없으면 새로 실행한다.
4. **발산 검사**: 재생 중 호출의 `(fn, args_hash)`가 저널과 다르면 `ExecutionDiverged`로 멈추고, 오류를 데이터로 모델에게 돌려준다. 저널은 고치지 않는다.

`Promise.all`처럼 호출이 동시에 나가면, 순번은 **호출을 낸 순서**로 매기고 결과가 **도착한 순서**도 저널에 남긴다. 재생할 때는 같은 순서로 결과를 넘긴다.
(이 동시성 확장은 아직 명세 밖이다. [미결 질문 F4](../open-questions.md).)

### 4.5 정책 hook

루프 hook(`transform_context`, `prepare_request`, `finish_turn`)에 더해, 정책은 **host 호출마다** 걸린다.

```rust
pub trait Policy: Send + Sync {
    fn before_effect(&self, call: &HostCall, grade: Grade, ctx: &RunCtx) -> Decision; // Allow | Park(Petition) | Deny(reason)
    fn after_effect(&self, call: &HostCall, outcome: &Outcome, ctx: &RunCtx);
}
```

| 정책 | 동작 |
|---|---|
| 주권 (제1조) | Philosophy, Vision을 건드리는 `canon.propose`는 `Park(Petition)`으로 바꾼다 |
| YOLO (제6조, 기본) | 그 밖의 모든 호출은 `Allow`. 묻지 않는다 |
| guarded (제6조, 선택) | `once` 등급만 `Park(Petition)` |
| 예산 (제6조) | 남은 예산이 없으면 `Deny`. 스크립트는 오류를 받고, 모델은 `report({status: "partial"})`로 끝낸다 |

CodeAct처럼 코드 블록 전체를 한 번에 승인하는 방식이 아니다. 호출 하나하나가 정책과 저널을 지난다.

### 4.6 명세가 보장하는 것

[`spec/Journal.tla`](../../spec/Journal.tla)는 다음 상황을 전부 탐색한다.
- 크래시가 최대 3번, 아무 지점에서나 난다.
- 주권자는 아무 답이나 준다.
- 결과 값도 아무것이나 나온다.

이 공간 전체에서 아래 성질을 증명한다. 17,821개 상태를 검사했고, 일부러 버그를 넣은 변형 네 개는 모두 해당 성질이 잡아냈다.

| 성질 | 뜻 | 조항 |
|---|---|---|
| `OnceAtMostOnce` | 비멱등 외부 효과는 크래시가 몇 번 나도 최대 한 번 | 6 |
| `IntentBeforeEffect` | 효과보다 의도가 먼저 기록된다 | 4·6 |
| `ReplayConsistent` | 재생된 스크립트는 저널과 같은 결과를 본다 | 3 |
| `RetryableNeverInterrupted` | `pure`·`safe`는 중단을 보지 않는다 | 5 |
| `ParkHasNoEffect` | 주권자의 답은 효과가 아니라 사람이 만든다 | 1 |
| `DoneIsComplete` | 끝난 실행의 모든 호출에는 결과가 있다 | 5 |
| `JournalAppendOnly` | 커밋된 결과는 바뀌지 않는다 | 3 |
| `Terminates` | 크래시가 유한하고 주권자가 언젠가 답하면 실행은 끝난다 | — |

---

## 5. `theseus-crew` — 역할, 정책, swarm

```rust
pub struct AgentSpec {
    pub role: RoleId,               // world/crew/*.md 또는 기본 역할
    pub model: ModelAlias,          // "deep" | "fast" | ... → 설정에서 provider/model로
    pub fallback: Vec<ModelAlias>,  // provider 장애·거절 시 다음 후보
    pub thinking: ThinkingLevel,
    pub host: HostGrant,            // 바인딩할 host 이름공간과 함수
    pub scope: ReadScope,           // Canon에서 읽을 수 있는 경로
    pub budget: Budget,             // tokens / cost / wall-time / turns / host 호출 수
}
```

| 역할 | host 이름공간 |
|---|---|
| Cartographer | `canon`, `thread`, `model`, `memo` |
| Scout | `canon`(읽기), `web`, `fs.read/list`, `model` |
| Shipwright | `canon`, `fs`, `sh`, `model` |
| Navigator | `canon`, `thread`, `budget` |
| Auditor | `canon`, `fs.read/list`, `sh`(테스트 실행), `model` |
| Herald | `canon`(읽기), `thread.task` |
| Logician | `canon`, `fs`, `sh`(TLC, Apalache) |

모든 역할에 `report`, `budget.remaining`, `log`가 있다. 일지 항목의 서명은 엔진이 역할과 모델 alias로 찍는다([항해일지](logbook.md)). `petition`은 Captain과 Navigator만 갖는다. 다른 Crew의 주권 문제는 정책이 `Park`로 바꾼다.

- **Swarm**: Task DAG → `JoinSet` + `Semaphore`. Crew run 하나는 독립된 루프 인스턴스 하나다.
- **fallback**: `Error`나 `Refusal`이면 `fallback` alias로 같은 세션 트리의 새 가지에서 재시도한다. 저널은 새 Execution으로 시작한다.
- **Auditor 독립성**: Review run은 생성 run과 다른 provider나 모델을 쓰도록 alias 정책으로 강제할 수 있다(제4조).

## 6. 실행 모드

| 모드 | 용도 |
|---|---|
| `theseus` (interactive) | TUI. captain과 TUI를 한 프로세스에서 실행 |
| `theseus --print` / `--json` | 한 번 실행하고 종료. JSON 모드는 이벤트 스트림을 그대로 출력 |
| `theseus rpc` | stdio JSON-RPC. TUI 분리, 에디터 통합 |

## 7. 테스트 전략

- **mock provider**: 정해 둔 스크립트를 내는 가짜 모델로 루프, 정책, 저널을 결정론적으로 테스트한다.
- **크래시 주입**: 각 seq의 의도 커밋 직후, 효과 직후, 결과 커밋 직후에 프로세스를 죽이고 재개한다. 그 결과가 `Journal.tla`의 성질을 지키는지 검사한다.
- **trace 검증**: 실제 실행의 이벤트 열이 명세의 행동인지 검사한다. TLC 반례는 그대로 회귀 테스트가 된다.
- **Api 계약 테스트**: Api 어댑터마다 같은 시나리오(텍스트, thinking, run 호출, 중단, 오류, 핸드오프)를 통과해야 한다.

## 8. 구현 순서

1. `theseus-ai`: 타입, `anthropic-messages` + `openai-completions`, mock, 카탈로그, alias
2. `theseus-script`: oxc 타입 제거, rquickjs 실행, 결정론 shim, 자원 한도
3. `theseus-ledger`(executions, journal) + `theseus-host` 최소판(`fs`, `sh`, `report`, `memo`)
4. `theseus-loop` + `theseus --print`: 실제 모델로 스크립트가 도는 것을 확인
5. 크래시 주입 테스트를 `Journal.tla` 성질에 맞춰 통과시킨다
6. `theseus-canon` → `theseus-crew` → `theseus-captain` → `theseus-tui`
