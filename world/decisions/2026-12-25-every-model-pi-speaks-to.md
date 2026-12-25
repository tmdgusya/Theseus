---
type: Decision
title: Theseus speaks to every chat model pi does
description: The model catalog is imported from the pi coding agent, every wire protocol those models need has an adapter, and one keyring keeps the credentials under a verified state machine.
status: draft
tags: [llm, providers, catalog, auth, tla]
generated: {by: "claude-code/opus-5.5", at: "2026-12-25T00:00:00Z"}
theseus:
  rationale: The owner asked for all the models pi supports. A model is a plank, so the more planks fit, the freer the ship. pi keeps a maintained catalog under the MIT license; importing it costs one script, and keeping our own would cost a person.
  alternatives:
    - Generate our own catalog from models.dev — it lacks what each host does differently on the wire, which is most of the work
    - Route everything through one gateway such as OpenRouter — one adapter, but one company between the ship and every model
    - Call pi as a subprocess — brings Node into a single Rust binary, and hides requests from the engine
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: extends, to: 2026-12-19-rust-provider-agnostic-harness.md}
---

# Theseus speaks to every chat model pi does

- **The catalog is imported, not written.** `scripts/import-pi-catalog.py` turns a pinned release of pi (version and checksum) into `pi.json`: 1,752 chat models of 43 providers. How each provider is keyed is our own file, `providers.toml`. The user's `models.toml` patches both, key by key. pi's image and classifier models are left out, because Theseus has no use for them.
- **An adapter only translates.** It builds a call and reads the reply. Access, sending, retries, framing and cancellation are in one place, so eleven protocols fail the same way.
- **A stored credential owns its provider.** The environment is read only when nothing is stored, and never as a fallback after a failed refresh: that would bill another account without a word. Crews in several processes share one stored sign-in, and a refresh token works once. `spec/Connection.tla` states what must hold, and the Rust state machine reaches exactly its states.
- **A Claude subscription signs in as Claude Code's client.** pi does this, and the owner asked for it. The client id, the token endpoint, the headers and the first system block on a subscribed call are Claude Code's. An API key still works, and `theseus login anthropic --key` stores one. Check Anthropic's terms before using the subscription sign-in.
- **Some sign-ins use a vendor's own OAuth client**, as pi does: GitHub Copilot, OpenAI Codex, Kimi, Meta and xAI know no other. The owner was told so and chose to keep them (2026-12-25).
