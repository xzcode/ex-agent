# EX Agent

[English](README.md) | [简体中文](README.zh-CN.md)

An independent Agent application for desktop, Web, Android and iOS, powered by a self-owned Rust execution engine.

**1.1.0-rc.2 — published development candidate; M39–M41 RC scope complete.** This batch covers M39–M41: task setup, conversation navigation and current-run results. Review the [tested source `e7f1ee105498ba4d98b4d7fc291a057a0fb8b886`](https://github.com/xzcode/ex-agent/commit/e7f1ee105498ba4d98b4d7fc291a057a0fb8b886), [CI run 50704714674](https://github.com/xzcode/ex-agent/actions/runs/50704714674) and [M39–M41 acceptance record](docs/M39-M41-ACCEPTANCE.md). [Release and downloads](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.2).

Desktop applications bundle EX Agent's local service and interface; Web and mobile clients share conversations when connected to the same configured service. No EX Pilot installation is required. See the [client guide](docs/CLIENTS.md), [native build guide](docs/clients-native.md), [M39–M41 plan](docs/M39-M41-PLAN.md) and [release notes](docs/RELEASE-NOTES.md).

**First run:** [Downloads, installation and model/host setup (中文)](docs/CLIENT-QUICKSTART.md). Controller archives include this guide; native installer users can use the online guide.

## Independent clients

| Client | Distribution | Task execution |
|---|---|---|
| Windows x64 | Desktop installer | Bundled service; configured Linux Worker for workspace operations |
| macOS Intel / Apple Silicon | Separate DMG packages | Bundled service; configured Linux Worker for workspace operations |
| Linux x86_64 | Desktop DEB package | Bundled service; local execution requires supported kernel isolation |
| Web | Static client in the service and a separate Web ZIP | The connected EX Agent service |
| Android | Independent application; debug APK | HTTPS connection to an EX Agent service |
| iOS | Independent application; Simulator app and unsigned device archive | HTTPS connection to an EX Agent service; device installation requires Apple signing |

The workbench provides task transcripts, tool activity, exact-action approval, session search, naming and archiving, light/dark themes, Chinese/English, keyboard navigation and phone layouts. Devices connected to the same service share its durable sessions and events. Each desktop instance owns its local loopback service and private state; its temporary address is not a phone endpoint, and separate services do not merge their sessions.

A fresh desktop installation starts an explicitly labeled offline model. Send `/chain` to execute the real local tool feedback loop and obtain 600. Actual model connections are configured by the host, with credentials outside the project. The UI selects permitted connections; it does not store model API keys or invent an available model.

The same-source verify job in [CI run 50704714674](https://github.com/xzcode/ex-agent/actions/runs/50704714674) passed 235 Rust tests, 32 frontend tests, 11 real-service browser flows and validation of 12 original PNG captures. The delivery matrix covers five controller targets and seven client groups: four desktop targets, Web, Android and iOS. Native application, controller and public-package verification: **passed on the same release source; all 71 public assets downloaded and verified**. Exact platform evidence and release status are recorded in [M39–M41 acceptance](docs/M39-M41-ACCEPTANCE.md).

The [current live-provider acceptance](docs/LIVE-ACCEPTANCE.json) is **pending**. Deterministic browser/native tasks use the real engine and tools; model responses come from the built-in mock or local protocol fixtures. Android distribution uses a debug signing certificate; iOS provides a Simulator app and an unsigned device archive, without a signed IPA or TestFlight distribution; macOS packages are not notarized. Emulator/simulator acceptance, physical-device validation, production signing and app-store publication remain separate results. See [release gates and platform limits](docs/RELEASE.md).

## Start, find and review tasks

1. **Write the task first.** On the home screen, enter a draft before creating a conversation. Send opens the model, task type and environment confirmation; Create and send submits once after the new conversation is confirmed. Closing that confirmation or changing conversations preserves the draft and prevents a late create response from sending it. Creating an empty conversation remains available.
2. **Keep the right context and find the right conversation.** New conversations prefer the selected conversation's model/profile/environment, then the most recently created configuration in this browser origin. Workspaces use actual paths and Workers use their IDs. The model control creates another conversation and copies its draft; existing bindings stay fixed. Pin frequent conversations, search the loaded list, and use a status shortcut to open the current approval, activity, result or outcome.
3. **Review the current task.** Results use the service's current run identity for the answer, tool cards and execution stage. Actual path/command and result summaries stay compact, while complete arguments and output remain expandable. Technical IDs are folded into details. Task history stays on the service; the conversation displays the currently loaded records.

Pins and remembered settings belong to this browser origin and do not synchronize between devices; desktop instances use a changing local address, so these preferences may reset after a restart. Activity hints apply to this page visit. The [client guide](docs/CLIENTS.md) explains history loading, task status and recovery.

If a submission acknowledgement is lost, the interface keeps the original request and checks its receipt without submitting it again.

## Interface previews

Original captures of EX Agent's actual Web client on desktop and phone viewports, using the real service and deterministic test tasks. Native installation acceptance is recorded separately in each release manifest. [Capture hashes and source identity](docs/screenshots/manifest.json). Screenshot/source synchronization: **all nine selected originals match this release source and the capture manifest**.

![EX Agent task draft and execution-context confirmation](docs/screenshots/ex-agent-desktop-draft-confirmation-en-light.png)

![EX Agent desktop workbench, Chinese dark theme](docs/screenshots/ex-agent-desktop-conversation-zh-dark.png)

![EX Agent pinned conversations on a phone viewport](docs/screenshots/ex-agent-mobile-pinned-sessions-zh-light.png)

[Current-task results](docs/screenshots/ex-agent-desktop-current-run-results-en-light.png) · [Phone conversation](docs/screenshots/ex-agent-mobile-conversation-zh-light.png) · [Phone exact-action approval](docs/screenshots/ex-agent-mobile-approval-zh-light.png)

Native application captures: [macOS Apple Silicon](docs/screenshots/ex-agent-macos-arm64-native-workspace.png) · [Android](docs/screenshots/ex-agent-android-native-conversation.png) · [iOS](docs/screenshots/ex-agent-ios-native-task.png). Mobile captures use the Android emulator and iOS simulator; the macOS capture is from the CI runner.

## Shared engine and historical evidence

M31–M38 completed its RC delivery scope in [1.1.0-rc.1](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.1), published on 2026-12-20 (Asia/Shanghai). Its [acceptance record](docs/M31-M38-ACCEPTANCE.md) remains historical evidence; the current M39–M41 candidate uses its own tested source and platform results.

M11–M30 is implemented in a 20-crate Rust workspace. Local/remote Workers, scoped child-agent scheduling, a Rust SDK, an authenticated HTTP API and EX Pilot's optional API integration share the same Runtime. SQLite recovery, exact-action approvals and independent task verification cover file and process operations. M01–M10 remain standalone and unchanged.

The historical **1.0.0** implementation was independently verified on OpenAI Responses / `gpt-6-luna`. Its unchanged [M30 live report](docs/M30-LIVE-ACCEPTANCE.json) records 14 model requests across Basic, Coding and Office. That evidence is bound to its tested source and does not validate the new candidate. Other providers and models retain their separately documented verification status.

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

Interactive commands include `/status`, `/connections`, `/tools`, `/stats`, `/reset`, `/switch NAME reset|visible`, `/resume`, `/abandon`, `/history`, `/events AFTER [LIMIT]`, `/discover QUERY`, `/activate NAME...` and `/exit`. `--version` reports the binary version without reading credentials. Provider switches occur between runs. `visible` transfers only user messages and final visible answers; neither mode transfers raw replay or tool transcripts. Failed switches preserve the current connection and history.

### Terminal experience

When both input and output are terminals, launching without `--prompt` or `--events` shows a compact session overview, grouped `/help`, readable `/status` and `/stats`, and a summary after each run. The current connection is marked in `/connections`. Mock mode is explicitly labeled as an offline simulation; missing usage remains unknown. `/pending` shows the complete action as indented JSON and retains the exact approval fingerprint.

In this human terminal mode, a misspelled slash command stays local and does not contact the model. Use `/say TEXT` to send literal text that begins with a slash, for example `/say /path/to/file needs review`. All existing mock scenario commands remain available when the selected provider is mock. These input conveniences do not introduce a full-screen TUI.

Piped or redirected input/output, `--prompt`, and `--events` retain the existing output prefixes, single-line JSON records, prompt semantics and exit codes. Use `--events` when a terminal consumer needs the original structured stream. EX Pilot uses the public API, so its graphical interface does not depend on this CLI formatting. See [CLI UX verification and handoff](docs/CLI-UX-VERIFICATION.md) for the offline checks and their source scope. Current candidate acceptance and historical M30 evidence are recorded separately.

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

The engine uses raw HTTP/SSE adapters and no model SDK, MCP SDK or external Agent framework. Basic mode exposes `add`, `multiply` and `uppercase`. Coding and Office profiles add real workspace tools through the same Registry and Runtime. Native Rust extensions remain trusted host code. Files/processes require the enforcing local adapter; all file changes, processes and MCP calls require exact approval. Profile files and server descriptions cannot grant that approval.

Local file execution currently requires Linux `openat2`; process execution additionally requires user/mount/network/IPC/PID namespaces, chroot and seccomp. There is no unrestricted fallback. MCP is explicitly pinned to the supported `2025-11-25` subset: stdio and POST Streamable HTTP, not all transports or extensions. Office artifacts are actual Markdown and CSV. Controllers on macOS and Windows use a host-configured Linux Worker for workspace operations; a portable binary does not imply a native sandbox on those systems.

## Workers, child agents and application integration

```sh
ex-agent-worker --config /private/worker.json --listen 127.0.0.1:7812
ex-agent --config /private/agent.toml --connection configured-model \
  --worker linux-build --profile coding --db /private/state/agent.sqlite --session remote-1
ex-agent-service --config /private/service.toml
```

The Worker revalidates tools against a pinned workspace and journals intent/outcome before returning results. A lost acknowledgement remains Unknown; querying a fingerprint never silently redispatches it. Artifact transfer includes actual bytes and SHA-256. Bearer-authenticated listeners are loopback-only; use an administered HTTPS endpoint or SSH forwarding for separate machines.

`agent_sdk::Engine` provides typed session/run/approval/cancel operations; `Client` and `EventFeed` expose the same API over bounded HTTP JSON with durable event cursors. Requests select host-allowlisted environments, connections and profiles. SQLite records idempotent admission and resource ownership before dispatch, including across service restarts. EX Pilot's `ex-agent-api` Runtime uses this API without parsing terminal text.

`agent_sdk::scheduler` runs independent child Runtime instances from a host-owned dependency graph. Tools and budgets can only narrow parent scope. Read-only children may overlap, conflicting work is serialized, and unresolved effects fence the resource. Dependency results are bounded task data, not authority. The scheduler is an embedded Rust API; HTTP v1 does not accept arbitrary scheduler environments.

- [API and SDK guide](docs/api.md), [Worker guide](docs/workers.md), [child-agent scheduling](docs/scheduler.md)
- [M26–M30 evidence and limits](docs/M26-M30-ACCEPTANCE.md), [builds, deployment and release gates](docs/RELEASE.md)

## Work with Coding or Office

Keep host configuration, the audit database and acceptance contracts outside the model-writable project. Select a real configured model connection for actual model-driven work; the default mock remains a deterministic pure-tool teaching fixture.

```sh
cargo run --locked -p agent-cli -- --workspace /absolute/project --check-environment
cargo run --locked -p agent-cli -- --profile coding --workspace /absolute/project --profile-info
cargo run --locked -p agent-cli -- --config /private/host/agent.toml --connection openai \
  --profile coding --workspace /absolute/project --db /private/state/agent.sqlite --session coding-1
```

In the CLI, `/pending` shows a concrete tool action, arguments, scope and fingerprint. `/approve FINGERPRINT` authorizes that one action and resumes. After restarting, use the same host configuration with `--db ... --resume coding-1 --approve-pending FINGERPRINT`. A changed action does not reuse the approval. Without persistent storage, keep the interactive process open to approve a paused action.

Use `--profile office` for `office_write_report` and `office_write_csv`. Explicit `--skill ID`, `--skill-manifest PATH` and `--reference PATH` load bounded workspace reference data. Their original contents are frozen for the session; a new session loads changed files. `/profile` shows the plan and source hashes.

`--mcp SERVER` selects a configured server for connection and discovery. `/discover mcp_` lists imported candidates; `/activate NAME...` replaces the complete active tool set. Connection/startup is a trusted host action, and each imported tool call still requires exact approval. The MCP server cannot activate itself.

`--verify /private/contracts/task.json` freezes a host-provided contract before execution and independently checks real artifacts and the current run's process journal. `/verify PATH` performs an explicit later check. Exit codes are 0 for completion with any requested verification passed, 1 for configuration/host errors, 2 for paused or unsuccessful runs, and 3 when completion fails task verification. Model completion alone is not task acceptance.

- [Engine guide and configuration (中文)](docs/ENGINE_GUIDE.md)
- [M26–M30 acceptance evidence and limits (中文)](docs/M26-M30-ACCEPTANCE.md)
- [M21–M25 historical acceptance evidence (中文)](docs/M21-M25-ACCEPTANCE.md)
- [Local execution](docs/local-execution.md), [MCP](docs/mcp.md), [Profiles and artifact verification](docs/profiles.md)
- [M16–M20 historical acceptance evidence (中文)](docs/M16-M20-ACCEPTANCE.md)
- [Storage and recovery](docs/storage.md), [context and events](docs/context.md), [tools and permissions](docs/tools-policy.md)
- [M11–M15 historical acceptance evidence (中文)](docs/M11-M15-ACCEPTANCE.md)
- Provider contracts: [OpenAI Responses](docs/provider-openai.md), [Claude](docs/provider-anthropic.md), [Chat Completions](docs/provider-chat.md), [Gemini](docs/provider-gemini.md)

## Architecture and roadmap

- [Architecture design (中文)](docs/ARCHITECTURE.md)
- [Engine and client roadmap M11–M41 (中文)](docs/ENGINE_ROADMAP.md)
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

The engine separates vendor protocols, runtime policy, enforcing execution adapters and CLI presentation. Coding and Office already share this core. Historical lessons remain unchanged.
