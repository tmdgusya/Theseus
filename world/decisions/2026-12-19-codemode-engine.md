---
type: Decision
title: Build the engine from scratch in Rust, with code mode only
description: The agent engine is built directly in Rust instead of wrapping an existing framework. The model has one tool, run, which executes a TypeScript script, and every capability is called through the host API inside the script. Crash recovery replays the call journal.
status: stable
tags: [harness, engine, codemode, durable, rust]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T16:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T16:00:00Z"}
theseus:
  rationale: >
    A script is a record that exposes the plan (the Thread), the call journal is the plank-swap record that carries identity forward (the ship),
    and a loop reduced to one tool and a journal can be proven end to end in TLA+ (the blueprint).
    With a single tool it is less tied to provider dialects, and large intermediate results do not flow into the context.
    Because we run YOLO, code mode's weakness (approval per code block) is not a problem for us.
  alternatives:
    - Wrap pi-durable — its per-commit persistence and "intent → effect → result" discipline are excellent. But it needs a separate Node process, its storage format can change with each minor version, the Ledger would split in two, and its state machine sits outside our specs. We take only the ideas
    - An off-the-shelf Rust engine (Rig, Goose, codex-rs) — Rig is a provider library; Goose and Codex are finished products. There is no place to make Charter hooks and the journal first-class
    - A traditional tool-call loop — every tool costs a round trip and every intermediate result flows into the context. The loop grows as complex as the number of tools
    - A mix of direct calls and code mode — two execution paths would have to be specified and verified. A task with one or two calls is served fine by a one-line script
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

# Build the engine from scratch in Rust, with code mode only

## Decision

1. **Build from scratch.** The engine is implemented directly in Rust. From [pi-durable](https://stacktoheap.com/blog/2026/10/05/pi-durable/)'s commit model, Microsoft CodeAct's single tool, and Cloudflare Code Mode's durable replay we take only the ideas.
2. **Code mode only.** The only tool the model sees is `run(code)`. Every capability (Canon, files, shell, web, Petition, report) is a **host API** called inside the script.
3. **Scripts are TypeScript.** Types are stripped and the script runs in-process on QuickJS (`rquickjs`). If more isolation is needed, it is swapped for [hyperlight-js](https://github.com/hyperlight-dev/hyperlight-js) behind the `ScriptRuntime` trait.
4. **Crash recovery is journal replay.**
   - Every host call goes through "commit intent → effect → commit result."
   - Resuming reruns the same script from the start. Calls that already have a result return the recorded one.
   - [`spec/Journal.tla`](../../spec/Journal.tla) defines the semantics.

## Consequences

- The loop becomes a one-tool loop. The existing [`AgentLoop.tla`](../../spec/AgentLoop.tla) holds regardless of the number of tools, so it stays as is, with `Journal.tla` attached beneath it.
- Policy hooks fire **on every host call**, not "before a tool call." They are not blurred to the code-block level as in CodeAct.
- The user will run large models, so there is no fallback path for models that are weak at tool calling.

Design: [Harness Engine](../architecture/harness-engine.md)
