# EX Agent

Learn how a coding agent works, from raw HTTP to an autonomous execution loop. Implemented in Rust without model SDKs or agent frameworks.

## Current lesson: M04

- [M01 — Raw model HTTP](lessons/m01/README.md) (learning accepted)
- [M02 — CLI chat](lessons/m02/README.md) (learning accepted)
- [M03 — Conversation history](lessons/m03/README.md) (learning accepted)
- [M04 — System prompt / 中文学习笔记](lessons/m04/README.md)
- [M04 source](lessons/m04/src/main.rs)
- [First ten lessons](ROADMAP.md)

```sh
cargo run --manifest-path lessons/m04/Cargo.toml -- --demo --trace
```

Set OPENAI_API_KEY locally and optionally OPENAI_MODEL for real requests; remove --demo to call the API. Use --prompt-file PATH to select a trusted local instruction file, or --no-instructions to omit the application instruction field. /reset clears conversation history, not instructions. /exit ends the program.

The demo only echoes text and prints request structure; it does not simulate instruction following. It makes no model requests. Never commit credentials or sensitive prompts.

The first ten lessons focus on learning; general-purpose engine design is deferred until after M10.
