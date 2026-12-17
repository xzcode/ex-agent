# EX Agent

Learn how a coding agent works, from raw HTTP to an autonomous execution loop. Implemented in Rust without model SDKs or agent frameworks.

## Current lesson: M02

- [M01 — Raw model HTTP](lessons/m01/README.md) (learning accepted)
- [M02 — CLI chat / 中文学习笔记](lessons/m02/README.md)
- [M02 source](lessons/m02/src/main.rs)
- [First ten lessons](ROADMAP.md)

Run the interactive offline demonstration (after Cargo has downloaded dependencies):

```sh
cargo run --manifest-path lessons/m02/Cargo.toml -- --demo --trace
```

For real model requests, set OPENAI_API_KEY locally and optionally OPENAI_MODEL, then run:

```sh
cargo run --manifest-path lessons/m02/Cargo.toml
```

Type a question and press Enter. Type /exit to leave. Each question is independent; conversation history comes in M03.
The demo echoes prompts locally, uses no API key, and makes no model requests. Real requests may incur API charges. Never commit credentials.

The first ten lessons focus on learning; general-purpose engine design is deferred until after M10.
