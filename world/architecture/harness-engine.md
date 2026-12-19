---
type: Design
title: Harness Engine
description: Theseus의 근간. provider-agnostic LLM 층, 최소한의 에이전트 루프, 그 위에 헌장을 hook으로 얹는 Crew 런타임으로 이루어진 Rust 하네스.
status: stable
tags: [harness, rust, llm, agent-loop, provider-agnostic]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: derived_from, to: ../decisions/2026-12-19-rust-provider-agnostic-harness.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: depends_on, to: knowledge-store.md}
    - {rel: part_of, to: crew-swarm.md}
---

# Harness Engine

## 0. 설계 원칙

1. **아래층은 Theseus를 모른다.** LLM 층과 에이전트 루프는 범용이다. Canon, 헌장, Crew 같은 개념은 위층에만 있다.
   [pi](https://github.com/badlogic/pi-mono)의 층 구조(`pi-ai` → `pi-agent-core` → 앱)를 그대로 따른다.
2. **코어는 작게, 정책은 hook으로.** 루프 자체에는 권한 시스템도 예산도 없다. 모두 hook으로 주입한다.
   헌장은 코드에 박히지 않고 hook 구현으로 존재한다.
3. **모델은 판자다.** provider, 모델, API 프로토콜은 런타임에 교체할 수 있다. 세션 도중에 바꿔도 transcript가 이어진다.
4. **실패는 값이다.** 스트림은 panic하거나 예외를 던지지 않는다. 에러와 중단은 이벤트와 `stop_reason`으로 끝난다.
5. **모든 것은 이벤트다.** UI, Ledger, 텔레메트리는 같은 이벤트 스트림을 구독한다.
6. **명세가 먼저다.** 루프의 의미는 [`spec/AgentLoop.tla`](../../spec/AgentLoop.tla)가 정의한다. 이벤트 이름은 명세의 액션 이름과 같다([형식 기반](formal-foundation.md)).

## 1. Crate 구조

```
crates/
├── theseus-ai        # ≈ pi-ai        provider-agnostic LLM 층
├── theseus-agent     # ≈ pi-agent-core 범용 에이전트 루프
├── theseus-canon     # OKF 번들 파싱·검증·쓰기, git
├── theseus-ledger    # SQLite: 세션 트리, tasks, runs, events, budget
├── theseus-crew      # Theseus 전용: 역할→에이전트, 헌장 hook, swarm dispatcher
├── theseus-captain   # 경작 루프 상태 기계 (결정론적 골격)
├── theseus-tui       # ratatui 클라이언트
└── theseus           # 바이너리: interactive / print·json / rpc 모드
```

의존 방향은 아래로만 흐른다. `theseus-ai`와 `theseus-agent`는 다른 프로젝트에서도 쓸 수 있는 독립 라이브러리로 유지한다.

```
theseus(bin) ─▶ captain ─▶ crew ─▶ agent ─▶ ai
                  │          ├────▶ canon
                  └──────────┴────▶ ledger
        tui ──(이벤트 구독 / RPC)──▶ captain
```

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

## 3. `theseus-agent` — 범용 에이전트 루프

### 3.1 루프

```
prompt(msg) ─▶ [turn]
   transform_context(messages)          # hook: 가지치기, 주입
   convert_to_llm(AgentMessage[]) ─▶ Message[]
   prepare_request(ctx) ─▶ Context      # hook: 요청 직전 재구성 (예산 확인, 모델 교체)
   ai.stream(...)  ──events──▶ subscribers
   tool calls?
     ├ 검증 ─▶ before_tool_call (hook: allow / block{reason} / ask)
     ├ 실행 (parallel | sequential)
     └ after_tool_call (hook: 결과 수정, terminate)
   steering 큐 확인 ─▶ 있으면 다음 turn에 주입
   finish_turn (hook: continue | end)
   tool call 없음 + follow-up 큐 ─▶ 다음 turn,  아니면 agent_end
```

### 3.2 이벤트

`AgentStart · AgentEnd · TurnStart · TurnEnd · MessageStart · MessageUpdate(StreamEvent) · MessageEnd ·
ToolExecutionStart · ToolExecutionUpdate · ToolExecutionEnd`

구독자는 `tokio::sync::broadcast`로 이벤트를 받는다.
**Ledger 기록 구독자는 barrier다**: 이벤트가 영속화되기 전에는 다음 tool을 실행하지 않는다(크래시 복구의 근거).

### 3.3 Tool trait

```rust
#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> &ToolSpec;
    fn label(&self) -> &str;                          // UI 표시용
    fn mode(&self) -> ExecMode { ExecMode::Parallel } // Sequential이 하나라도 있으면 배치 전체를 순차 실행
    fn effect(&self) -> Effect;                       // Read | Propose | Local | External
    async fn execute(&self, call: ToolCallCtx, args: Value,
                     cancel: CancellationToken, progress: ProgressTx)
        -> Result<ToolOutput, ToolError>;
}
pub struct ToolOutput { pub content: Vec<UserContent>, // LLM이 보는 것
                        pub details: Value,            // UI·Ledger가 보는 것
                        pub terminate: bool }
```

- `Err`는 `is_error: true` 결과로 모델에 전달된다. 에러 텍스트를 성공 결과로 위장하지 않는다.
- 병렬로 실행해도 `ToolResult`는 **모델이 호출한 순서대로** 한 메시지에 담는다.
- `Effect`는 pi에는 없는 Theseus 추가분이다. 정책 hook이 tool 이름이 아니라 **효과의 종류**로 판단하게 해 준다.

### 3.4 Transcript와 AgentMessage

```rust
pub enum AgentMessage {
    Llm(Message),
    System(SystemNote),          // 세션 중 운영자 지시, tool 집합 변경 공지
    Custom(Box<dyn CustomMessage>), // 위층 정의: WorldNotice, PetitionAnswer, BudgetWarning …
}
```

`convert_to_llm`이 Custom을 LLM이 이해하는 형태로 낮추거나 걸러낸다.
시스템 프롬프트 변경도 **transcript에 추가하는 메시지**로 표현한다. 앞부분을 고치지 않으므로 append-only와 캐시가 함께 유지된다.

### 3.5 Steering과 Follow-up

- `steer(msg)`: 진행 중인 run에 끼어든다. 현재 turn의 tool들이 끝난 뒤 다음 LLM 호출 전에 주입된다. TUI에서 사용자가 작업 중인 Crew에게 말을 걸 때 쓴다.
- `follow_up(msg)`: run이 멈출 차례일 때 이어서 돌린다.
- 모드는 `OneAtATime | All`.

### 3.6 세션 = 트리

세션은 **부모 포인터를 가진 엔트리들의 append-only 트리**다(Ledger `session_entries(id, parent_id, kind, payload)`).
분기(branch)는 과거 엔트리에서 새 자식을 다는 것일 뿐이다. 되감기, 다른 모델로 재시도, A/B 비교가 모두 공짜로 따라온다.
JSONL로 내보내고 가져올 수 있다.

---

## 4. `theseus-crew` — 헌장을 hook으로

아래 두 층 위에서 Theseus다운 것을 만든다. 모두 `theseus-agent`의 hook과 Tool로 구현한다.

### 4.1 AgentSpec ← Crew Role 문서

```rust
pub struct AgentSpec {
    pub role: RoleId,                   // world/crew/*.md 또는 기본 역할
    pub model: ModelAlias,              // "deep" | "fast" | ... → 설정에서 provider/model로 해석
    pub fallback: Vec<ModelAlias>,      // provider 장애·거절 시 다음 후보
    pub thinking: ThinkingLevel,
    pub tools: Vec<ToolId>,             // 역할 문서의 capabilities
    pub scope: ReadScope,               // Canon에서 읽을 수 있는 경로
    pub budget: Budget,                 // tokens / cost / wall-time / turns
}
```

시스템 프롬프트는 짧게 유지한다(pi 철학). 구성은 **헌장 요약 + 역할 문서 + 출력 규약**이다.
Task 브리핑(Task, `serves` 경로, 관련 Principle, 관련 개념)은 첫 user 메시지로 준다.
고정 접두부는 모든 Crew가 공유해서 캐시가 잘 맞게 한다.

### 4.2 헌장 hook

| 헌장 | hook | 동작 |
|---|---|---|
| 제1조 주권 | `before_tool_call` | Philosophy·Vision을 건드리는 Proposal은 항상 `Ask` → Petition 생성 → run은 `AwaitingApproval`로 정지(영속화) → 사용자 응답 시 재개 |
| 제3·4조 판자·출처 | Tool 설계 | Crew에게 Canon **쓰기 tool은 없다.** `canon.read / canon.search / canon.propose`만 준다. propose는 Ledger `proposals`에 들어간다 |
| 제6조 절제 | `before_tool_call` | `yolo` 모드(기본값): 모든 Effect를 `Allow`. `guarded` 모드: `Effect::External`만 `Ask`. 어느 쪽이든 실행 전에 intent를 Ledger에 기록 |
| 제6조 절제 | `prepare_request` / `finish_turn` | 누적 `Usage.cost`가 예산을 넘으면 경고 SystemNote를 주입하고, 한도에 이르면 `End` |
| 제5조 정직 | `submit_result` tool | 결과를 `done / partial / blocked / failed` 중 하나로 반드시 보고하게 한다(strict schema). 이 tool이 `terminate` |

정책은 `Policy` trait 하나로 추상화한다: `fn decide(&self, call, effect, autonomy) -> Allow | Ask(Petition) | Deny(reason)`.

### 4.3 Swarm dispatcher

- Task DAG → `tokio::task::JoinSet` + `Semaphore`(동시 실행 수 한도). Crew run 하나는 독립된 `Agent` 인스턴스 하나다.
- **sub-agent는 1급 기능이다.** pi는 의도적으로 빼지만, Theseus는 swarm이 존재 이유이므로 넣는다.
  다만 Crew가 Crew를 직접 부르지는 않는다. 하위 작업은 Navigator가 Task로 등록하고 Dispatcher가 띄운다. 그래서 모든 실이 Ledger에 남는다.
- provider fallback: `Error`(429 소진, 5xx) 또는 `Refusal`이면 `fallback` alias로 **같은 세션 트리의 새 가지**에서 재시도한다.
- Auditor 독립성: Review run은 생성 run과 **다른 provider 또는 모델**을 쓰도록 alias 정책으로 강제할 수 있다(헌장 제4조를 모델 수준에서 구현).

### 4.4 Tool 집합 (최소)

| Tool | Effect | 기본 부여 |
|---|---|---|
| `canon.read`, `canon.search`, `canon.thread(id)` | Read | 전 역할 |
| `canon.propose(diff, rationale)` | Propose | 전 역할 |
| `fs.read`, `fs.edit`, `fs.write` | Local | Shipwright (작업 디렉터리로 한정) |
| `bash` | Local | Shipwright. 샌드박스 없이 실행([YOLO 결정](../decisions/2026-12-19-yolo-execution.md)) |
| `web.fetch`, `web.search` | Read | Scout (provider 내장 도구가 있으면 그것을, 없으면 자체 구현) |
| `submit_result` | — | 전 역할, 종료용 |

pi처럼 tool은 적게, 설명은 짧게 둔다. 외부 시스템 연동은 CLI와 README 조합으로 하고, MCP는 나중에 어댑터 Tool로 붙인다.

---

## 5. 실행 모드와 프로세스

| 모드 | 용도 |
|---|---|
| `theseus` (interactive) | TUI. 내부적으로 captain + TUI를 한 프로세스에서 실행 |
| `theseus --print` / `--json` | 한 번 실행하고 종료. 스크립트와 CI용. JSON 모드는 이벤트 스트림을 그대로 출력 |
| `theseus rpc` | stdio JSON-RPC. TUI를 분리하거나 에디터와 통합할 때 |

이벤트 enum이 전부 serde이므로 세 모드는 같은 코어 위의 얇은 껍데기다.

## 6. 테스트 전략

- **`mock` provider**: 스크립트로 정의한 `StreamEvent` 시퀀스를 재생한다. 루프, hook, 헌장 정책을 결정론적으로 테스트한다.
- **녹화와 재생**: 실제 provider 응답을 세션 트리 그대로 저장한 뒤 회귀 테스트로 재생한다.
- **명세 trace 검증**: 테스트와 실제 실행의 이벤트 열이 `spec/*.tla`의 행동인지 검사한다. TLC 반례는 그대로 mock 회귀 테스트가 된다.
- **Api 계약 테스트**: Api 어댑터마다 같은 시나리오(텍스트, thinking, 병렬 tool, 중단, 에러, 핸드오프)를 통과해야 한다. 실제 호출은 opt-in 플래그 뒤에 둔다.

## 7. 구현 순서 제안

1. `theseus-ai`: 타입, `openai-completions` + `anthropic-messages` 두 Api, mock, 카탈로그, alias
2. `theseus-agent`: 루프, 이벤트, Tool trait, steering, 세션 트리(메모리)
3. `theseus --print`: 최소 CLI로 1·2층을 실제로 검증
4. `theseus-ledger`, `theseus-canon` 최소판 → `theseus-crew`(헌장 hook, dispatcher)
5. `theseus-captain` + `theseus-tui`
