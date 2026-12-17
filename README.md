# EX Agent

Learn how a coding agent works, from raw HTTP to an autonomous execution loop. Rust, raw model HTTP, no agent framework.

## Current lesson: M06

- [M01 — Raw model HTTP](lessons/m01/README.md) (learning accepted)
- [M02 — CLI chat](lessons/m02/README.md) (learning accepted)
- [M03 — Conversation history](lessons/m03/README.md) (learning accepted)
- [M04 — System prompt](lessons/m04/README.md) (learning accepted)
- [M05 — Streaming and SSE](lessons/m05/README.md) (learning accepted)
- [M06 — First function call / 中文学习笔记](lessons/m06/README.md)
- [Tool definition and execution](lessons/m06/src/tools.rs)
- [First ten lessons](ROADMAP.md)

```sh
cargo run --manifest-path lessons/m06/Cargo.toml -- --demo --trace
```

Enter /tool for a fictional streamed model call followed by real local addition (100+200), /bad-tool for invalid arguments, /tool-interrupt for an unfinished response. /reset clears history; /exit exits.

For real model requests, configure OPENAI_API_KEY locally and optionally OPENAI_MODEL, then omit --demo. Ask the model to use the add tool. It can choose text instead of a call. This lesson stops after executing a tool locally; M08 will implement feedback. No tool-result request is sent, and incomplete tool turns are not stored.

Never commit credentials or publish sensitive traces. The first ten lessons focus on learning; general-purpose engine design is deferred until after M10.
