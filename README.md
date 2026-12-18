# EX Agent

A Rust-native, general-purpose Agent Harness, developed from first principles.

**Status:** M11–M15 are implemented as an independent Rust workspace: shared runtime, native pure tools, streaming adapters for OpenAI Responses, Claude Messages, Chat Completions compatible services, and Gemini. Offline contracts run real HTTP/SSE against local fixtures and execute the real tool loop. External model API smoke tests remain pending; fixture success is not live validation. M01–M10 remain standalone and unchanged.

## Run the engine

```sh
cargo run --locked -p agent-cli -- --demo --prompt /chain --events
cargo run --locked -p agent-cli -- --demo --prompt /recover
```

The first demo executes `add(100, 200)` and feeds its result into `multiply(300, 2)`, returning 600. Model decisions and usage are simulated; the runtime, tools and feedback are real. Run without `--prompt` for an interactive CLI.

Copy [config.example.toml](config.example.toml) to a private path, enter model IDs available in your account, and set the connection's credential environment variable locally. The program does not load `.env` files. Then:

```sh
cargo run --locked -p agent-cli -- --config /absolute/path/agent.toml --check-config
cargo run --locked -p agent-cli -- --config /absolute/path/agent.toml --connection openai
```

Config validation does not read credentials or make network requests. Selecting a non-mock connection and sending a prompt makes real API requests. Custom endpoint origins require an explicit credential variable; HTTPS and certificate verification are enforced, except for explicitly enabled local HTTP connections.

Interactive commands: `/connections`, `/tools`, `/stats`, `/reset`, `/switch NAME reset|visible`, `/exit`. Provider switches occur between runs. `visible` transfers only user messages and final visible answers; neither mode transfers raw replay or tool transcripts. Failed switches preserve the current connection and history.

## Verification and current scope

```sh
python3 scripts/check_architecture.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The engine has no model SDK or external Agent framework. Its only executable tools are pure arithmetic/string functions. Persistence, workspace access, Shell, MCP, permission isolation, remote workers and EX Pilot integration are later milestones. Completion means the model ended the turn, not that a separate business acceptance test passed.

- [Engine guide and configuration (中文)](docs/ENGINE_GUIDE.md)
- [M11–M15 acceptance evidence and limits (中文)](docs/M11-M15-ACCEPTANCE.md)
- Provider contracts: [OpenAI Responses](docs/provider-openai.md), [Claude](docs/provider-anthropic.md), [Chat Completions](docs/provider-chat.md), [Gemini](docs/provider-gemini.md)

## Architecture and roadmap

- [Architecture design (中文)](docs/ARCHITECTURE.md)
- [Engine roadmap M11–M30 (中文)](docs/ENGINE_ROADMAP.md)
- [Learning and project roadmap](ROADMAP.md)

## Learning series

- [M01 — Raw model HTTP](lessons/m01/README.md)
- [M02 — CLI chat](lessons/m02/README.md)
- [M03 — Conversation history](lessons/m03/README.md)
- [M04 — System prompt](lessons/m04/README.md)
- [M05 — Streaming and SSE](lessons/m05/README.md)
- [M06 — First function call](lessons/m06/README.md)
- [M07 — Tool Registry](lessons/m07/README.md)
- [M08 — Tool result feedback](lessons/m08/README.md)
- [M09 — Agent Loop](lessons/m09/README.md)
- [M10 — Agent Runtime](lessons/m10/README.md)

Run the M10 educational implementation:

```sh
cargo run --manifest-path lessons/m10/Cargo.toml -- --demo --trace --events
```

Try /chain, /recover, /retry-after-tool, /retry-exhausted, /quota, /loop, /missing-usage, /incomplete, /stats and /exit. Offline model decisions and usage are simulated; local Rust tools and control flow run for real.

Set OPENAI_API_KEY locally and optionally OPENAI_MODEL for live requests; omit --demo. Live integration has not been independently verified. Never commit credentials or publish sensitive traces.

The engine separates vendor protocols, runtime policy, pure tool execution and CLI presentation. Future coding and office profiles will share this core. Historical lessons remain unchanged.
