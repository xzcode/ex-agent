# EX Agent

A Rust-first learning project: raw model HTTP, SSE, tool calling and autonomous runtime. No model SDK or agent framework.

## Current lesson: M10

- [M01 — Raw model HTTP](lessons/m01/README.md)
- [M02 — CLI chat](lessons/m02/README.md)
- [M03 — Conversation history](lessons/m03/README.md)
- [M04 — System prompt](lessons/m04/README.md)
- [M05 — Streaming and SSE](lessons/m05/README.md)
- [M06 — First function call](lessons/m06/README.md)
- [M07 — Tool Registry](lessons/m07/README.md)
- [M08 — Tool result feedback](lessons/m08/README.md)
- [M09 — Agent Loop](lessons/m09/README.md)
- [M10 — Agent Runtime / 中文学习笔记](lessons/m10/README.md)
- [Learning roadmap](ROADMAP.md)

```sh
cargo run --manifest-path lessons/m10/Cargo.toml -- --demo --trace --events
```

Try /chain, /recover, /retry-after-tool, /retry-exhausted, /quota, /loop, /missing-usage, /incomplete, /stats and /exit. Offline model decisions and usage are simulated; local Rust tools and control flow run for real.

Optional per-turn controls: --max-steps N (attempts including retries, default 12), --max-retries N (default 2), --max-tokens N (reported-token continuation threshold, not a hard billing cap), --max-output-tokens N (per-response cap). Set OPENAI_API_KEY locally and optionally OPENAI_MODEL for live requests; omit --demo.

M10 completes the foundation implementation. General-purpose engine architecture is deferred until the learner accepts M10. Never commit credentials or publish sensitive traces.
