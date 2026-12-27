---
type: Design
title: Harness Engine
description: The foundation of Theseus. A Rust engine that puts a code-mode-only loop on top of a provider-agnostic LLM layer and exposes every capability as a host API that goes through the journal.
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

The model thinks, the script shows the plan, and the journal remembers what happened.

## Status (build)

As of commit `2d68708` (2026-12-19), `theseus-ai`, `theseus-loop`, `theseus-script`, `theseus-host`, `theseus-ledger`, `theseus-canon` and `theseus-crew` are built. These parts differ from the text below:

- §1 Crates: there is no `theseus-captain`. The build adds `theseus-dream`, `theseus-fantasy`, `theseus-improve` and `theseus-night` for the night. The binary depends on `ai`, `crew`, `fantasy`, `host`, `loop` and `tui`.
- §2.1 Catalog (2026-12-25): eleven Apis and `mock`: `anthropic-messages`, `openai-completions`, `openai-responses`, `azure-openai-responses`, `openai-codex-responses`, `google-generative-ai`, `google-vertex`, `google-interactions`, `bedrock-converse-stream`, `mistral-conversations` and `pi-messages`. The models are imported from pi ([Decision](../decisions/2026-12-25-every-model-pi-speaks-to.md)). There is no `refresh()` for dynamic providers.
- §2.4 Options: there is no `cache` policy and no `tool_strict`. `session` names the conversation for hosts that keep one on the same server. Where a cache has to be asked for (Claude, on Anthropic, Bedrock and OpenRouter), a request with a session asks for it; one without does not, because writing a cache costs extra.
- §2.7 Cost: always estimated from catalog prices, with their tiers for long inputs. A cost the provider reports is not read.
- §0 and §4.5 Budget: budgets are not a `Deny` policy on every host call. The loop checks the meter between turns and ends the run with a budget stop (§2.7). Scripts read `budget.remaining()`.
- §3.4 Session tree: each run's session is one linear chain, because a trigger refuses an entry whose parent is not the run's last entry. A retry on the next model is a new run of the same Task.
- §4.2 host API: built are `canon.read`, `search`, `related`, `why` and `propose`; `thread.task`, `propose` and `talk` ([the talk behind the work](conversation.md#the-talk-behind-the-work)); `fs.read`, `list`, `write` and `edit`; `sh`; `memo.get` and `set`; `petition.ask`; `log.write` and `correct`; `budget.remaining`; `sleep`; and `report`. Not bound: `canon.history`, `web.*`, `model.ask` for crews (dream phases call `model.ask` as a journaled call), and `procedures.*`.
- `fs.list` leaves out what git and Theseus keep for themselves (`.git`, `.theseus`) and what a `.gitignore` names, unless the glob begins with its path. What was left out is on the script's console, journaled beside the result, so a resumed run is told the same.
- §4.5 Policies: `Yolo` is the default. `Guarded` exists, but no option or setting selects it.
- §5 Roles: the grants differ from the table. `theseus crew` prints them. No role has a `model` namespace. The Navigator, the Shipwright and the generic `crew` role have `petition.ask`. It takes `{ question, options? }`, with two to six short options the user can pick from.
- §6 Run modes: there is no `theseus rpc`. `--print` and `--json` are options of `run`, `dispatch` and `resume`. A bare `theseus` on a terminal opens the TUI in the same process as the engine.

## 0. Design rules derived from the Philosophy

Every engine rule comes from the three principles and the Charter. Each rule is listed with the mechanism that enforces it.

| Principle | Engine rule | Mechanism |
|---|---|---|
| [Ship of Theseus](../philosophy/ship-of-theseus.md) | The model, the provider, and the script runtime are replaceable planks. The record carries identity | `theseus-ai` alias, `ScriptRuntime` trait, append-only transcript and journal |
| | Append, do not modify | Committed messages and journal entries are immutable. Retries and forks are kept as new branches |
| [Ariadne's Thread](../philosophy/ariadnes-thread.md) | Make the plan visible | The model's action is always a **script**. The script is the record of the plan |
| | Every action hangs on the Thread | An Execution hangs on Run → Task → Voyage, and every host call has a sequence number (seq) |
| | The model can see the Thread too | `canon.why(id)` reads the path up to the Vision; `thread.task()` reads the goal currently being served, `thread.talk()` the talk it came from |
| [Daedalus' Blueprint](../philosophy/daedalus-blueprint.md) | The spec defines the semantics | The loop is [`AgentLoop.tla`](../../spec/AgentLoop.tla); durable execution is [`Journal.tla`](../../spec/Journal.tla) |
| | Event names are the spec's action names | `JournalIntent`, `JournalEffect`, `JournalOutcome`, `JournalReplay`, … |
| | Deterministic skeleton, probabilistic judgment | Only the model and `model.ask` make judgments. Replay, policy, and budget are deterministic code |

The Charter's Articles show up as the shape of the host API.

| Article | host API rule |
|---|---|
| Article 1 Sovereignty | What only the user can decide goes through `petition.ask`. This call **parks** the execution, and when the user's answer enters the journal, it resumes through replay. A change to the World is asked about by `canon.propose` alone: the script goes on, and the user picks once, with the change in front of them |
| Article 2 the Thread | There are no orphan executions. An Execution is never created without a Task. Subtasks are registered with `thread.propose` and launched by the Navigator |
| Article 3 plank | There is no Canon write API. There is only `canon.propose` |
| Article 4 provenance | Every host call is recorded in the journal (who, which call number in which script, what). A Proposal carries its execution and seq as provenance |
| Article 5 Candor | An execution ends only with `report({status})`. The status is one of four: `done · partial · blocked · failed`. Errors come back as data and are not hidden |
| Article 6 Restraint | YOLO: effects are not asked about. Instead, the **intent is committed before the effect**, and a non-idempotent effect does not happen twice even across a crash. Budget is checked on every host call and every turn |
| Article 7 Formality | Journal replay semantics follow the properties verified with TLC (§4.6) |

## 1. Crate layout

```
crates/
├── theseus-ai        # ≈ pi-ai          provider-agnostic LLM layer
├── theseus-loop      # code mode loop: the only tool is run
├── theseus-script    # script runtime: TS type stripping, QuickJS, determinism shim, resource limits
├── theseus-host      # host API: capability implementations and effect grades, .d.ts generation
├── theseus-ledger    # SQLite: session tree, executions, journal, tasks, runs, budget
├── theseus-pictures  # a picture made ready to leave the machine: by content, no metadata, bounded
├── theseus-canon     # OKF bundle parsing, validation, writing, git
├── theseus-crew      # role → agent, Charter policy, swarm dispatcher
├── theseus-captain   # cultivation loop state machine (deterministic skeleton)
├── theseus-tui       # ratatui client
└── theseus           # binary: interactive / print·json / rpc modes
```

```
theseus(bin) ─▶ captain ─▶ crew ─▶ loop ─▶ ai
                  │          │       └───▶ script ◀── host ──▶ canon
                  └──────────┴───────────────────────────────▶ ledger
        tui ──(event subscription / RPC)──▶ captain
```

`theseus-ai`, `theseus-loop`, and `theseus-script` stay general-purpose libraries that know nothing about Theseus.
Every Theseus-specific capability lives in `theseus-host`.

---

## 2. `theseus-ai` — provider-agnostic LLM layer

### 2.1 Three separate concepts: Api / Provider / Model

| Concept | Definition | Examples |
|---|---|---|
| **Api** | A wire protocol implementation. Builds HTTP requests and parses SSE | `anthropic-messages`, `openai-responses`, `openai-completions`, `google-generative-ai` |
| **Provider** | The runtime unit. Owns the model catalog, auth, and base URL, and picks an Api per model | `anthropic`, `openai`, `openrouter`, `ollama`, `groq`, user-defined |
| **Model** | A metadata record | See below |

`openai-completions` alone covers most compatible endpoints, such as OpenRouter, Groq, xAI, Ollama, llama.cpp, and vLLM.
Adding a new provider usually takes **one snippet of config**. Implementing a new Api is rare.

```rust
pub struct Model {
    pub id: String,                 // provider-internal ID
    pub provider: ProviderId,
    pub api: ApiId,
    pub name: String,
    pub base_url: Option<Url>,
    pub input: Modalities,          // text | image | pdf ...
    pub reasoning: ReasoningSupport,// set of supported ThinkingLevels
    pub context_window: u32,
    pub max_output: u32,
    pub cost: Cost,                 // input/output/cache_read/cache_write per MTok
    pub compat: Compat,             // differences such as strict tool schema, caching style, parallel tools, system message position
}
```

- **Catalog**: a JSON file bundled at build time (imported from pi by `scripts/import-pi-catalog.py`), under how each provider is keyed (`providers.toml`), under the user's `~/.config/theseus/models.toml`. Each layer patches the one before key by key. `refresh()` updates dynamic providers (Ollama's `/api/tags`, etc.).
- **Model alias**: the upper layers of Theseus speak in aliases instead of concrete model IDs (`captain`, `deep`, `fast`, `cheap`, `vision`).
  The alias → `provider/model` mapping lives in config. Switching vendors takes one line of config.

### 2.2 Unified message model

```rust
pub enum Message {
    User      { content: Vec<UserContent>, ts: Timestamp },
    Assistant (AssistantMessage),
    ToolResult{ call_id: ToolCallId, tool: String, content: Vec<UserContent>,
                is_error: bool, ts: Timestamp },
}

pub enum AssistantContent {
    Text     { text: String, meta: Option<ProviderMeta> },
    Thinking { text: String, meta: Option<ProviderMeta> }, // may be a summary, may be an empty string
    ToolCall { id: ToolCallId, name: String, arguments: serde_json::Value,
               meta: Option<ProviderMeta> },
}

pub struct AssistantMessage {
    pub content: Vec<AssistantContent>,
    pub stop_reason: StopReason,   // Stop | Length | ToolUse | Refusal | Error | Aborted
    pub error: Option<String>,
    pub usage: Usage,              // normalized tokens + computed cost
    pub model: ModelRef,           // the provider/model/api that produced this message
    pub response_id: Option<String>,
}

/// Opaque data the provider requires to get back (signed thinking, encrypted reasoning, etc.).
pub struct ProviderMeta { pub api: ApiId, pub model: String, pub blob: serde_json::Value }
```

`Context { system: Vec<SystemBlock>, messages: Vec<Message>, tools: Vec<ToolSpec> }` is the whole request.
Context is plain data and serializes with serde, so session storage, replay, and handoff all build on it.

### 2.3 Unified stream events

This follows pi's event model. Blocks arrive interleaved, so `index` is the join key.

```rust
pub enum StreamEvent {
    Start,
    TextStart{index}, TextDelta{index, delta}, TextEnd{index, text},
    ThinkingStart{index}, ThinkingDelta{index, delta}, ThinkingEnd{index, text},
    ToolCallStart{index, id, name},
    ToolCallDelta{index, delta, partial_args: Value},  // best-effort partial parse, at least {}
    ToolCallEnd{index, call},                         // not yet schema-validated
    Done{reason, message: AssistantMessage},
    Error{reason: ErrorReason /* Error | Aborted */, partial: AssistantMessage},
}
```

- Ordering guarantee: `Start → … → Done` or `Start → … → Error`. If preparing the request fails, a single `Error` arrives.
- Cancellation uses `tokio_util::sync::CancellationToken`. On abort, the stream ends with `Aborted` along with the partial content so far.
- The API is one function: `fn stream(&self, model, ctx, opts, cancel) -> impl Stream<Item = StreamEvent>`. The convenience function `complete()` collects the stream to the end.

### 2.4 Normalized options and capabilities

| Unified option | Meaning | Per-Api translation (adapter's job) |
|---|---|---|
| `thinking: ThinkingLevel` | `Off·Minimal·Low·Medium·High·XHigh·Max` | Provider dialects such as effort, reasoning_effort, thinking budget |
| `cache: CachePolicy` | Cache hints on the stable prefix | Explicit breakpoints / automatic caching / prompt cache key / ignored if unsupported |
| `max_output`, `stop` | — | Passed through |
| `tool_strict` | Ask for strict schema adherence | Only when `compat` supports it |

**Rule: unsupported options are never silently ignored.** A `Warning` event is emitted instead.
For example, sending an image to a model without vision support drops the image and emits a warning.
Provider-specific options pass through unchanged via `opts.extra: Map<ApiId, Value>` (the escape hatch).

### 2.5 Tool definition and validation

- `ToolSpec { name, description, parameters: JsonSchema }`. For Rust types, the schema comes from a `schemars` derive.
- `validate_tool_call(spec, call)` applies loose coercion (`"3"`→3, single value→array) and then validates against the JSON Schema. On failure it builds a `ToolResult{is_error: true}` with the list of errors so the model can retry.

### 2.6 Cross-provider handoff (plank replacement)

Switching models leaves the transcript as it is. When building a request, the Api adapter **projects it for the target model**.

| Block | Same api+model | Different model |
|---|---|---|
| `Thinking` + `meta` | Resend `meta.blob` byte for byte | If there is text, wrap it in `<thinking>` tags as Text; otherwise omit |
| `ToolCall.id` | Unchanged | Remapped deterministically to fit the target Api's ID format rules |
| Image | Unchanged | If the target lacks vision, `[image omitted]` text plus a warning. The crew never lets it come to this: it asks only models that take pictures, or leaves one out with a reason on record ([Conversation](conversation.md#pictures)) |

**Append-only transcript invariant**: a message that has been sent is never modified. Some providers invalidate or reject
signed reasoning when the earlier part of the conversation changes. So a change is always made by **appending a new message** (the same as the plank principle).
The cache hit rate also depends on this invariant.

### 2.7 Auth, usage, cost

- **The keyring owns auth**, by the rules of [`Connection.tla`](../../spec/Connection.tla). A credential stored in `~/.config/theseus/auth.json` (mode 0600: an API key with its settings, or a sign-in) owns its provider. Only when nothing is stored does the environment count: key variables, then AWS profiles or Google's default credentials.
- A sign-in's token is refreshed five minutes before it expires, under a lock all processes share, because a refresh token works once. Whoever gets the lock looks again first. Once an exchange has started it is finished and stored even if the run is aborted. A failed refresh is an error, never a reason to try the environment.
- `Usage { input, output, cache_read, cache_write, cost: Cost, cost_source: Reported | Estimated }`.
  If the provider reports cost, that value is used; otherwise it is estimated from catalog prices. The budget hook uses this value.
- **Metering.** Every model request that goes out is one append-only `spend` row in the Ledger, written by whoever made it: the loop's `Meter` for a run's turn (answered, failed or aborted), the caller of a host call such as a dream's `model.ask`. The Ledger stamps origin and role from the run or execution, so spend is attributed run → Task, origin, role and the model that answered. Cost is recorded only when the model has a price; otherwise it is unknown, not zero.
- **Budgets.** Nothing is limited until the user limits it. `[budget]` in the ship's configuration (`.theseus/config.toml` beside the Ledger) caps tokens and USD per UTC day, per Task (all its runs) and per run. The Ledger keeps every change with its source. Before each request the loop asks its meter; once a binding budget has run out the run ends with `StopReason::Budget { turns, spend }`, `spend` naming the budget (`AgentLoop.tla` `SpendExhausted`). `budget.remaining()` returns what is left of the tightest binding budget.
- **Turns.** A run takes as many as it needs. The user may limit them: `--max-turns`, or else the lower of `turns` in a World's `crew/<role>.md` and `[budget] run = { turns = N }`. A run that reaches the limit ends with `StopReason::Budget { turns, set_by }`, and `set_by` names the setting (`AgentLoop.tla` `TurnsExhausted`). Without a limit a run ends when the model finishes, when the user stops it, or when the provider fails for good.
- **Going on after a limit.** "Continue" on work that a limit ended makes a new Task whose first run goes on from the last message of the run before, in the same folder. It counts only its own turns, against the limits of that moment. Work that ended for another reason starts over.
- **A long run and the context window.** The transcript keeps everything. What is sent is fitted to the model: once it fills 90% of the room, it is brought down to half of it (`Folding.tla`). First the results of old steps are folded: how they began and ended stays, with the error, the exit codes and the id of the execution. Then the oldest steps are left out, and a note takes their place with what the model had said at each, why it ran its script (`why`) and the ids of the executions. The results of the newest 5 steps are folded only when that is not enough. `exec.read` opens the record of an execution of the same Task. The task, the user's words and the newest step always stay. Where a provider still says that the prompt is too long, less is sent, up to 12 times.
- Retries: 429 and 5xx are retried with exponential backoff. The `retry-after` header is honored.
  **Provider fallback** (the next candidate for the same alias) is a policy of the upper layer (`theseus-crew`), not this layer.

---

## 3. `theseus-loop` — a loop with one tool

### 3.1 What the model sees

```
system   Charter summary · role document · host API declarations (.d.ts) · output conventions
tools    run(code: string)            ← this one only
messages transcript (append-only)
```

The host API declarations are generated from the Rust definitions in `theseus-host`. Every Crew shares this prefix of the system prompt, so caching works well.
The Task briefing (the Task, its `serves` path, related Principles) is given as the first user message.

### 3.2 Turn

```
turn:
  transform_context(messages)            # what fits the model: old results folded, then oldest steps left out, with a note
  prepare_request(ctx)                   # hook: budget check, model swap
  ai.stream(...)  ──events──▶ subscribers
  no run(code) ─▶ interactive: the reply ends. Crew: SystemNote "end with report", then next turn
  run(code)    ─▶ create Execution ─▶ run script (§4)
                    ─▶ ToolResult { return value, console output (truncated), errors (as data) }
  report() called ─▶ run ends
  the queue of words said to the run (Ledger) ─▶ heard before the next turn, in one commit with what ran
  finish_turn (hook: continue | end)
```

- If one assistant message contains several `run` calls, they execute one at a time in call order. Parallelism happens inside the script with `Promise.all`.
- Large intermediate results stay in script variables. Only the `return` value and the output go back to the model.
  If the output exceeds the limit, it is truncated; the full text stays in the Ledger and only a reference is returned.
- Loop semantics (turns, result pairing, steering, abort, a limit the user set) are exactly [`AgentLoop.tla`](../../spec/AgentLoop.tla). That spec holds for any number of tools.
- What the user says to a crew at work is in the Ledger before anybody hears it (`words`), and that a run heard it is in the commit of the message that tells it (`heard`). So a crash or a change of model neither loses a word nor tells it twice. A report is not taken while a word waits ([`Words.tla`](../../spec/Words.tla)).

### 3.3 Events

Loop: `AgentStart · AgentEnd · TurnStart · TurnEnd · MessageStart · MessageUpdate · MessageEnd · ToolExecutionStart · ToolExecutionEnd`

Execution: `ExecutionStart · JournalIntent · JournalEffect · JournalOutcome · JournalReplay · JournalInterrupted · ExecutionParked · ExecutionEnd · ExecutionDiverged`

Every event is a serde enum and is broadcast with `tokio::sync::broadcast`. **The Ledger subscriber is a barrier.** No next effect happens until its commit finishes.

### 3.4 Transcript and session tree

- `AgentMessage = Llm(Message) | System(SystemNote) | Custom(..)`. Changes to system instructions are also expressed as messages appended to the transcript.
- A session is an append-only tree of entries with parent pointers (Ledger `session_entries`). Rewinding, retrying with another model, and forking all add a new branch.
- An entry names a picture by its hash (`{type: image, mime_type, sha256, attachment}`). The bytes are in the Ledger's `images`, once, and are put in when a request is built.
- The user runs large models. There is no fallback path (code block parsing, etc.) for models that are weak at tool calling.

---

## 4. `theseus-script` + `theseus-host` — scripts and the journal

### 4.1 Execution pipeline

```
code(TS) ─▶ type stripping (oxc) ─▶ QuickJS context (fresh)
          ─▶ install determinism shim ─▶ bind host API ─▶ run ─▶ return / report / error
```

- **Runtime**: `rquickjs`. A new Runtime per execution. Memory limit, stack limit, and a time limit via interrupts.
  If more isolation is needed, swap in `hyperlight-js` (QuickJS inside a micro-VM) behind the `ScriptRuntime` trait.
- **YOLO**: the sandbox is not a permission barrier. It is only the execution medium. Capabilities come in through the host API, and the host API runs with the user's permissions. With [the shield](../decisions/2026-12-26-shield-for-crews.md) on, which is the user's choice and off by default, `sh` and the file calls keep them everywhere but over Theseus's own things.
- **Determinism shim**: `Date.now`, `new Date()`, `Math.random`, and `crypto.getRandomValues` are replaced with host calls that go through the journal.
  The only timer is the `sleep()` host call. There is no `fetch`, `require`, or `process`. So the same script with the same journal produces the same execution.
- **State between executions**: interpreter state is discarded when an execution ends. Values that must carry over go in `memo`. All state lives in the Ledger.

### 4.2 host API

This is the skeleton of the declarations the model sees. Each function carries an **effect grade** (§4.3).

```ts
declare const canon: {
  read(id: ConceptId): Promise<Concept>;                              // pure
  search(q: string, o?: { kind?: string; limit?: number }): Promise<Hit[]>; // pure
  related(id: ConceptId, rel?: Rel): Promise<Edge[]>;                 // pure
  why(id: ConceptId): Promise<ThreadPath>;                            // pure  follow the Thread up to the Vision
  history(id: ConceptId): Promise<Plank[]>;                           // pure  plank replacement history
  propose(change: Change, rationale: string): Promise<ProposalId>;    // safe  there is no write
};
declare const thread: {
  task(): Promise<Task>;                                              // pure  the Task currently served, and its path
  propose(task: NewTask): Promise<TaskId>;                            // safe  register a subtask
};
declare const fs: {
  read(path: string): Promise<string>;                                // pure
  list(glob: string): Promise<string[]>;                              // pure
  write(path: string, text: string): Promise<void>;                   // safe
  edit(path: string, edits: Edit[]): Promise<void>;                   // once
};
declare function sh(cmd: string, o?: { cwd?: string; timeout?: number; idempotent?: boolean }): Promise<ShResult>; // once (safe if idempotent)
declare const web: {
  fetch(url: string): Promise<Page>;                                  // pure
  search(q: string): Promise<Hit[]>;                                  // pure
};
declare const model: {
  ask<T>(alias: Alias, prompt: string, schema?: JsonSchema): Promise<T>; // pure  tool-less judgment call
};
declare const memo: { get<T>(k: string): Promise<T | undefined>; set(k: string, v: unknown): Promise<void> }; // pure / safe
declare const budget: { remaining(): Promise<Budget> };              // pure
declare const petition: { ask(p: Petition): Promise<Answer> };       // park  the sovereign's decision
declare const log: {                                                  // safe  Logbook
  write(e: { kind: "position" | "event" | "decision" | "weather" | "note";
           text: string; cites: Ref[] }): Promise<EntryId>;   // rejected without provenance
  correct(of: EntryId, e: { text: string; cites: Ref[] }): Promise<EntryId>;  // the original stays as is
};
declare function report(r: { status: "done" | "partial" | "blocked" | "failed";
                             summary: string; evidence?: Ref[] }): never; // ends the execution
```

Each role gets different namespaces bound (Scout has no `fs.write` or `sh`, etc.). Unbound names do not appear in the declarations either.

`model.ask` is not a Crew. It is a single tool-less judgment. Use it when a script needs a judgment inside it, such as classifying items in a list with a cheap model.
A Crew never calls another Crew directly. Subtasks are recorded with `thread.propose` and launched by the Dispatcher.

### 4.3 Effect grades and the journal

Every host call follows this order.

```
assign seq ─▶ before_effect(policy) ─▶ commit JournalIntent ─▶ effect ─▶ commit JournalOutcome ─▶ result to script
```

| Grade | Meaning | On resume, if there is an intent but no outcome |
|---|---|---|
| `pure` | Read | Run it again |
| `safe` | Idempotent effect (doing it twice with the same key gives the same result) | Run it again. The idempotency key is `(execution_id, seq)` |
| `once` | Non-idempotent external effect | **Do not run it again.** Throw an `Interrupted` error into the script. The model checks the state and decides whether to redo it |
| `park` | Waits for the sovereign's answer | Park the execution. When the answer is committed to the journal, it resumes through replay |

Ledger tables:

```sql
executions(id, run_id, turn, code, code_hash, status, started_at, ended_at,
           origin,      -- waking | dream | gate. Stamped by the engine; the model cannot write it
           plank_set)   -- the plank vector this execution used (rigging/procedure versions, binary sha). The starting point for theseus why
journal(execution_id, seq, fn, args_hash, grade, state /* intent|done */, result, at,
        PRIMARY KEY (execution_id, seq))
```

### 4.4 Resume and replay

1. When the process comes back up, it finds Executions that are `running` or `parked` (with an answer arrived).
2. It runs the same `code` from the start in a fresh runtime.
3. At each host call, it looks up the journal entry with the same seq.
   - If there is an outcome, it returns the record without the effect (`JournalReplay`).
   - If there is only an intent, it follows the grade table.
   - If there is nothing, it runs the call fresh.
4. **Divergence check**: if a call's `(fn, args_hash)` during replay differs from the journal, it stops with `ExecutionDiverged` and returns the error to the model as data. The journal is not modified.

When calls go out concurrently, as with `Promise.all`, seq numbers follow **the order the calls were issued**, and the journal also records **the order results arrived**. Replay hands back results in the same order.
(This concurrency extension is not yet in the spec. [open question F4](../open-questions.md).)

#### What work changed

Crews share one folder with each other, with their commands and with the user, so the folder alone cannot say who changed what. The Ledger says it, in the order of [`spec/Changes.tla`](../../spec/Changes.tla).

- **A write is recorded before it is made.** `fs.write` and `fs.edit` commit what the file holds and what they put there (`file_changes`, with each text kept once by its hash), and only then write. When a write runs again after a crash and finds its own text, the first record stands. Whether the call came to pass is the journal's word: a refused or failed call changed nothing, and one cut off while writing is told as unsure.
- **No call opens the ledger's own files.** SQLite's locks belong to the process: closing any other handle on the ledger, its `-wal` or its `-shm` drops them all, and another process may then write into the middle of a commit. So `fs.read`, `fs.write` and `fs.edit` refuse a path that is, or leads to, one of them, and say how to read the records: `theseus log` and `theseus why` in a shell, which is a process of its own. Whatever else Theseus opens by a name somebody gave it (attachments, pages, `.gitignore` files) goes the same way (`theseus_ledger::files`).
- **What a work changed** is the recorded calls of its Task and its parts, file by file. Calls that follow on each other are one change. When something else changed the file in between, that is said, and its lines are not shown as the work's own.
- **What a command changed nobody sees.** After `sh`, the files of the folder that changed while it ran are named (`command_looks`), except those that hold what a recorded call put there. A deleted file leaves nothing to see, so the names in the folder are taken before the command as well, and one that is there no more is named as deleted. Nobody is said to have done it.
- **Not known, and said so:** files that git is told to leave out, what tools fetch or build (`node_modules`, `target` and the like), files outside the folder, commands cut off by a crash, and a folder too large to look over in half a second (a quarter before the command).
- **Of a file that may hold secrets** (known by its name, such as `.env`) only the name is kept here. The journal still holds what a script read from it, and the code of a script that wrote it: a run that was cut off is taken up from them. Files that are no text, or over 256 KB, are named without their lines.

### 4.5 Policy hooks

On top of the loop hooks (`transform_context`, `prepare_request`, `finish_turn`), policy applies to **every host call**.

```rust
pub trait Policy: Send + Sync {
    fn before_effect(&self, call: &HostCall, grade: Grade, ctx: &RunCtx) -> Decision; // Allow | Park(Petition) | Deny(reason)
    fn after_effect(&self, call: &HostCall, outcome: &Outcome, ctx: &RunCtx);
}
```

| Policy | Behavior |
|---|---|
| YOLO (Article 6, default) | Every call is `Allow`. Nothing is asked. `canon.propose` changes nothing, so it needs no policy: the Proposal itself waits for the user (Article 1) |
| guarded (Article 6, optional) | Only the `once` grade becomes `Park(Petition)` |
| Budget (Article 6) | `Deny` when no budget remains. The script gets an error, and the model ends with `report({status: "partial"})` |

This is not like CodeAct, which approves a whole code block at once. Each call passes through policy and the journal one by one.

### 4.6 What the spec guarantees

[`spec/Journal.tla`](../../spec/Journal.tla) explores all of the following.
- Up to 3 crashes, at any point.
- The sovereign gives any answer.
- Results take any value.

Across this whole space it proves the properties below. 17,821 states were checked, and each of four deliberately buggy mutations was caught by the matching property.

| Property | Meaning | Article |
|---|---|---|
| `OnceAtMostOnce` | A non-idempotent external effect happens at most once, however many crashes occur | 6 |
| `IntentBeforeEffect` | The intent is recorded before the effect | 4·6 |
| `ReplayConsistent` | A replayed script sees the same results as the journal | 3 |
| `RetryableNeverInterrupted` | `pure` and `safe` never see an interruption | 5 |
| `ParkHasNoEffect` | The sovereign's answer is made by a person, not by an effect | 1 |
| `DoneIsComplete` | Every call in a finished execution has an outcome | 5 |
| `JournalAppendOnly` | Committed outcomes do not change | 3 |
| `Terminates` | If crashes are finite and the sovereign eventually answers, the execution ends | — |

---

## 5. `theseus-crew` — roles, policy, swarm

```rust
pub struct AgentSpec {
    pub role: RoleId,               // world/crew/*.md or a default role
    pub model: ModelAlias,          // "deep" | "fast" | ... → provider/model from config
    pub fallback: Vec<ModelAlias>,  // next candidates on provider outage or refusal
    pub thinking: ThinkingLevel,
    pub host: HostGrant,            // host namespaces and functions to bind
    pub scope: ReadScope,           // paths in the Canon it may read
    pub budget: Budget,             // tokens / cost / wall-time / turns / number of host calls
}
```

| Role | host namespaces |
|---|---|
| Cartographer | `canon`, `thread`, `model`, `memo` |
| Scout | `canon` (read), `web`, `fs.read/list`, `model` |
| Shipwright | `canon`, `fs`, `sh`, `model` |
| Navigator | `canon`, `thread`, `budget` |
| Auditor | `canon`, `fs.read/list`, `sh` (running tests), `model` |
| Herald | `canon` (read), `thread.task` |
| Logician | `canon`, `fs`, `sh` (TLC, Apalache) |

Every role has `report`, `budget.remaining`, `exec.read`, and `log`; every role but the one that talks with the user has `thread.talk`. The engine stamps the signature on each log entry with the role and model alias ([Logbook](logbook.md)). Only the Captain and the Navigator have `petition`. Policy turns other Crews' Sovereignty questions into `Park`.

- **Swarm**: Task DAG → `JoinSet` + `Semaphore`. One Crew run is one independent loop instance.
- **fallback**: on `Error` or `Refusal`, retry with the `fallback` alias on a new branch of the same session tree. The journal starts with a new Execution.
- **Auditor independence**: alias policy can force a Review run to use a different provider or model from the run that produced the work (Article 4).

## 6. Run modes

| Mode | Use |
|---|---|
| `theseus` (interactive) | TUI. Runs the captain and the TUI in one process |
| `theseus --print` / `--json` | Run once and exit. JSON mode prints the event stream as is |
| `theseus rpc` | stdio JSON-RPC. Separate TUI, editor integration |

## 7. Test strategy

- **mock provider**: a fake model that emits predefined scripts, for deterministic tests of the loop, policy, and journal.
- **Crash injection**: kill the process right after each seq's intent commit, right after the effect, and right after the outcome commit, then resume. Check that the result keeps the properties of `Journal.tla`.
- **Trace validation**: check that the event sequence of a real execution is a behavior of the spec. TLC counterexamples become regression tests as they are.
- **Api contract tests**: every Api adapter must pass the same scenarios (text, thinking, run call, abort, error, handoff).

## 8. Implementation order

1. `theseus-ai`: types, `anthropic-messages` + `openai-completions`, mock, catalog, alias
2. `theseus-script`: oxc type stripping, rquickjs execution, determinism shim, resource limits
3. `theseus-ledger` (executions, journal) + a minimal `theseus-host` (`fs`, `sh`, `report`, `memo`)
4. `theseus-loop` + `theseus --print`: confirm scripts run against a real model
5. Make the crash injection tests pass against the `Journal.tla` properties
6. `theseus-canon` → `theseus-crew` → `theseus-captain` → `theseus-tui`
