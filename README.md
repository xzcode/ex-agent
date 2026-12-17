# EX Agent

Learn how a coding agent works, from raw HTTP to an autonomous execution loop. Implemented in Rust without model SDKs or agent frameworks.

## Current lesson: M01

- [中文学习笔记](lessons/m01/README.md)
- [Rust source](lessons/m01/src/main.rs)
- [First ten lessons](ROADMAP.md)

Run the offline demonstration (after Cargo has downloaded dependencies):

```sh
cargo run --manifest-path lessons/m01/Cargo.toml -- --demo
```

For a live request, set OPENAI_API_KEY locally and optionally OPENAI_MODEL, then run:

```sh
cargo run --manifest-path lessons/m01/Cargo.toml -- "Explain an AI agent in one sentence."
```

No API key is needed for the demo. Real API requests may incur API charges. The demo response is fictional. Do not commit credentials.

The first ten lessons focus on learning; general-purpose engine design is deferred until after M10.
