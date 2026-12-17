# EX Agent

Learn how a coding agent works, from raw HTTP to an autonomous execution loop. Implemented in Rust without model SDKs or agent frameworks.

## Current lesson: M05

- [M01 — Raw model HTTP](lessons/m01/README.md) (learning accepted)
- [M02 — CLI chat](lessons/m02/README.md) (learning accepted)
- [M03 — Conversation history](lessons/m03/README.md) (learning accepted)
- [M04 — System prompt](lessons/m04/README.md) (learning accepted)
- [M05 — Streaming, SSE and async / 中文学习笔记](lessons/m05/README.md)
- [M05 CLI](lessons/m05/src/main.rs), [SSE parser](lessons/m05/src/sse.rs), [streaming client](lessons/m05/src/streaming.rs)
- [First ten lessons](ROADMAP.md)

```sh
cargo run --manifest-path lessons/m05/Cargo.toml -- --demo --trace
```

Set OPENAI_API_KEY locally and optionally OPENAI_MODEL for live requests; remove --demo to call the API. The demo uses fictional SSE events and usage, not actual model inference. /fail and /interrupt simulate failure and interrupted SSE only in demo mode. /reset clears conversation history, /exit ends the program. Prompt options remain available.

The first ten lessons focus on learning; general-purpose engine design is deferred until after M10. Never commit credentials or publish sensitive traces.
