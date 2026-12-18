# EX Agent

A Rust-native, general-purpose Agent Harness, developed from first principles.

**Status:** M11–M20 are implemented in a 12-crate Rust workspace. The engine combines four raw HTTP/SSE model adapters with durable SQLite sessions, crash recovery, request-context planning, cancellable asynchronous tools, dynamic tool selection and host-controlled permissions. Only pure tools are enabled; file/Shell executors are the next milestones. External model API smoke tests remain pending. M01–M10 remain standalone and unchanged.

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

Interactive commands include `/connections`, `/tools`, `/stats`, `/reset`, `/switch NAME reset|visible`, `/resume`, `/abandon`, `/history`, `/events AFTER [LIMIT]`, `/discover QUERY`, `/activate NAME...` and `/exit`. Provider switches occur between runs. `visible` transfers only user messages and final visible answers; neither mode transfers raw replay or tool transcripts. Failed switches preserve the current connection and history.

## Save and resume a session

```sh
cargo run --locked -p agent-cli -- --demo --db .ex-agent/sessions.sqlite --session study --prompt /chain
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --resume study --prompt /recover
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --list-sessions
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --session study --history
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --session study --events-after 0
cargo run --locked -p agent-cli -- --check-environment
```

`--resume ID` without a prompt resumes pending work; an idle session displays its last report and enters the CLI. Pending work must be resumed or explicitly abandoned before starting another run. Session inspection does not load model credentials. Without `--db`, state is in memory only.

Use a dedicated private database directory. On Unix the adapter creates directories with mode 0700 and files with mode 0600, and rejects unsafe existing permissions. Stored user input, provider replay and tool results are private plaintext state, not an encrypted database. Failed runs can be queried in the durable event archive even when their model-visible context is rolled back.

An interrupted tool intent is an **unknown outcome**, not permission to execute again. Saved results and fully received model responses are consumed on resume without repeating the completed operation. No claim of arbitrary external exactly-once execution is made.

## Verification and current scope

```sh
python3 scripts/check_architecture.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The engine has no model SDK or external Agent framework. Its built-in tools are `add`, `multiply` and `uppercase`. Trusted Rust extensions use an asynchronous registry, offline nested JSON Schema validation, active-tool snapshots and exact-action authorization. OS isolation probing does not grant execution authority: restricted operations fail closed because this version has no enforcing file/process/network executor. Shell, MCP, workers and EX Pilot integration remain later milestones. Completion means the model ended the turn, not that a separate business acceptance test passed.

- [Engine guide and configuration (中文)](docs/ENGINE_GUIDE.md)
- [M16–M20 acceptance evidence and limits (中文)](docs/M16-M20-ACCEPTANCE.md)
- [Storage and recovery](docs/storage.md), [context and events](docs/context.md), [tools and permissions](docs/tools-policy.md)
- [M11–M15 historical acceptance evidence (中文)](docs/M11-M15-ACCEPTANCE.md)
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
