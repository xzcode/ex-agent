# EX Agent

Learn how a coding agent works, from raw HTTP to an autonomous execution loop. Implemented in Rust without model SDKs or agent frameworks.

## Current lesson: M03

- [M01 — Raw model HTTP](lessons/m01/README.md) (learning accepted)
- [M02 — CLI chat](lessons/m02/README.md) (learning accepted)
- [M03 — Conversation history / 中文学习笔记](lessons/m03/README.md)
- [M03 source](lessons/m03/src/main.rs)
- [First ten lessons](ROADMAP.md)

Run the offline demonstration (after Cargo has downloaded dependencies):

```sh
cargo run --manifest-path lessons/m03/Cargo.toml -- --demo --trace
```

For real model requests, set OPENAI_API_KEY locally and optionally OPENAI_MODEL, then run:

```sh
cargo run --manifest-path lessons/m03/Cargo.toml -- --trace
```

Type a question and press Enter. Use /reset to clear the in-memory history and /exit to leave. The demo echoes prompts locally and /fail simulates a failed request (demo only). It uses no API key and makes no model requests. Real requests may incur API charges. Never commit credentials.

M03 replays text messages only, not the complete reasoning/tool protocol. The first ten lessons focus on learning; general-purpose engine design is deferred until after M10.
