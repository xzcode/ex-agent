# EX Agent

Learn how a coding agent works, from raw HTTP to an autonomous execution loop. Rust, raw model HTTP, no agent framework.

## Current lesson: M09

- [M01 — Raw model HTTP](lessons/m01/README.md)
- [M02 — CLI chat](lessons/m02/README.md)
- [M03 — Conversation history](lessons/m03/README.md)
- [M04 — System prompt](lessons/m04/README.md)
- [M05 — Streaming and SSE](lessons/m05/README.md)
- [M06 — First function call](lessons/m06/README.md)
- [M07 — Tool Registry](lessons/m07/README.md)
- [M08 — Tool result feedback](lessons/m08/README.md)
- [M09 — Agent Loop / 中文学习笔记](lessons/m09/README.md)
- [First ten lessons](ROADMAP.md)

```sh
cargo run --manifest-path lessons/m09/Cargo.toml -- --demo --trace --max-steps 12
```

Try /chain (two dependent tools), /recover (correct a rejected call), /loop (request budget), /duplicate (repeated call ID), /tool or /multiply. Fictional model SSE events drive actual local Rust tools, not real model inference. For live requests set OPENAI_API_KEY locally, optionally OPENAI_MODEL, then omit --demo. Each model response may request at most one tool, but the agent can perform multiple consecutive calls in a user turn. A final response without a tool ends the turn. The positive request limit is configurable. No new tool is executed on the final allowed model request.

M10 will focus on the basic Runtime. General-purpose engine design is deferred until after M10. Never commit credentials or publish sensitive traces.
