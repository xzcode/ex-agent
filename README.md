# EX Agent

Learn how a coding agent works, from raw HTTP to an autonomous execution loop. Rust, raw model HTTP, no agent framework.

## Current lesson: M08

- [M01 — Raw model HTTP](lessons/m01/README.md)
- [M02 — CLI chat](lessons/m02/README.md)
- [M03 — Conversation history](lessons/m03/README.md)
- [M04 — System prompt](lessons/m04/README.md)
- [M05 — Streaming and SSE](lessons/m05/README.md)
- [M06 — First function call](lessons/m06/README.md)
- [M07 — Tool Registry](lessons/m07/README.md)
- [M08 — Tool result feedback / 中文学习笔记](lessons/m08/README.md)
- [First ten lessons](ROADMAP.md)

```sh
cargo run --manifest-path lessons/m08/Cargo.toml -- --demo --trace
```

Try /tool, /multiply, /uppercase, /bad-tool, /unknown-tool, /tool-interrupt, /feedback-fail, /feedback-call and /reset. The demo replays fictional model events and executes actual local Rust functions. It feeds their actual results to a deterministic simulated follow-up. No API request occurs in demo mode.

For real model requests, set OPENAI_API_KEY and optionally OPENAI_MODEL locally and omit --demo. Each tool turn is limited to one execution and one follow-up request, with tool_choice=none for the follow-up. M09 introduces autonomous iteration.

The first ten lessons focus on learning; general-purpose engine design is deferred until after M10. Never commit credentials or publish sensitive traces.
