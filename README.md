# EX Agent

A Rust-native, general-purpose Agent Harness, developed from first principles.

**Status:** M01–M10 foundation implementation is complete and preserved as standalone lessons. M10 offline CI passed. General-purpose engine architecture is planned; the production workspace (M11 onward) is not implemented yet. Live model API validation is tracked separately.

## Architecture and roadmap

- [Architecture design (中文)](docs/ARCHITECTURE.md)
- [Engine roadmap M11–M30 (中文)](docs/ENGINE_ROADMAP.md)
- [Learning and project roadmap](ROADMAP.md)

## Learning series

- [M01 — Raw model HTTP](lessons/m01/README.md)
- [M02 — CLI chat](lessons/m02/README.md)
- [M03 — Conversation history](lessons/m03/README.md)
- [M04 — System prompt](lessons/m04/README.md)
- [M05 — Streaming and SSE](lessons/m05/README.md)
- [M06 — First function call](lessons/m06/README.md)
- [M07 — Tool Registry](lessons/m07/README.md)
- [M08 — Tool result feedback](lessons/m08/README.md)
- [M09 — Agent Loop](lessons/m09/README.md)
- [M10 — Agent Runtime](lessons/m10/README.md)

Run the M10 educational implementation:

```sh
cargo run --manifest-path lessons/m10/Cargo.toml -- --demo --trace --events
```

Try /chain, /recover, /retry-after-tool, /retry-exhausted, /quota, /loop, /missing-usage, /incomplete, /stats and /exit. Offline model decisions and usage are simulated; local Rust tools and control flow run for real.

Set OPENAI_API_KEY locally and optionally OPENAI_MODEL for live requests; omit --demo. Live integration has not been independently verified. Never commit credentials or publish sensitive traces.

The upcoming engine will keep vendor protocols, the runtime, tool execution, persistence and interfaces decoupled. Coding and office agents will share the same core. No existing agent framework or model SDK is required. Historical lessons remain unchanged.
