# EX Agent

Learn how a coding agent works, from raw HTTP to an autonomous execution loop. Rust, raw model HTTP, no agent framework.

## Current lesson: M07

- [M01 — Raw model HTTP](lessons/m01/README.md) (learning accepted)
- [M02 — CLI chat](lessons/m02/README.md) (learning accepted)
- [M03 — Conversation history](lessons/m03/README.md) (learning accepted)
- [M04 — System prompt](lessons/m04/README.md) (learning accepted)
- [M05 — Streaming and SSE](lessons/m05/README.md) (learning accepted)
- [M06 — First function call](lessons/m06/README.md) (learning accepted)
- [M07 — Tool Registry / 中文学习笔记](lessons/m07/README.md)
- [Registry](lessons/m07/src/registry.rs), [Tools](lessons/m07/src/tools.rs)
- [First ten lessons](ROADMAP.md)

```sh
cargo run --manifest-path lessons/m07/Cargo.toml -- --demo --trace
```

Use /tools to list registered tools. In offline mode, /tool, /multiply and /uppercase replay fictional streamed model calls followed by real local execution. /unknown-tool, /bad-tool and /tool-interrupt demonstrate rejected or incomplete requests. /reset clears history; /exit exits.

For live model requests, configure OPENAI_API_KEY locally and optionally OPENAI_MODEL, then omit --demo. This lesson keeps single-call execution and does not send tool results back to the model. M08 covers result feedback.

The first ten lessons focus on learning; general-purpose engine design is deferred until after M10. Never commit credentials or publish sensitive traces.
