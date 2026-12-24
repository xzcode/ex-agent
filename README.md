# EX Agent

[English](README.md) | [简体中文](README.zh-CN.md)

An independent Agent application for desktop, Web, Android and iOS, powered by a self-owned Rust execution engine.

**[1.1.0-rc.4 — M45–M47 published](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.4).** Read long conversations without losing your place, find text in the current conversation, inspect and copy recorded tool text, reuse prompts in the draft, and reach available actions from the composer or command menu. Release source: `2705257443b36020df41c4625f28ab5ceaeb837d`; [CI run 51565562404](https://github.com/xzcode/ex-agent/actions/runs/51565562404), successful execution evidence from attempts 1 / 2 / 3 / 5; published **2026-12-24 20:06:14 (Asia/Kuala_Lumpur)**. All 13 required gates passed and all 71 public assets were verified. See the [downloads](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.4), [M45–M47 plan](docs/M45-M47-PLAN.md) and [acceptance record](docs/M45-M47-ACCEPTANCE.md).

Desktop applications bundle EX Agent's local service and interface; Web and mobile clients share conversations when connected to the same configured service. No EX Pilot installation is required. See the [client guide](docs/CLIENTS.md), [native build guide](docs/clients-native.md) and [release notes](docs/RELEASE-NOTES.md).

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

**The complete matrix passed on the release source.** The [verify job](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371205844) passed 235 Rust tests, 59 frontend tests and all 16 real-service browser flows. Four desktop applications, Android, iOS and five controller targets completed their own task and package checks. All five controllers returned the strict literal `/chain` result: 600, three model responses and two successful tools; each runtime recovery suite passed all 14 cases. The publisher verified the tag, exact asset set and remote bytes for 71 public assets. The [acceptance record](docs/M45-M47-ACCEPTANCE.md) keeps this source's jobs, artifacts and hashes separate from prechecks and historical releases.

Apple jobs were cancelled before a runner was assigned in the attempts listed in the acceptance record. Only unfinished jobs and their dependent publication step were retried on the same source; later retries were submitted individually. Previously passed evidence was retained with its actual execution job ID and attempt.

All four desktop applications saved and independently verified 179-byte Markdown exports. Both mobile applications completed an HTTPS task with visible 600, a verified receipt, event cursor 32, confirmed cleanup and service exit 0. Native desktop reports verify event-cursor handling but do not record a numeric cursor value. The iOS package contains the exact Simulator executable used by its UI test. Native mobile coverage includes HTTPS sign-in, creation, sending, results, receipts and cleanup; exact approval and lost-response flows are covered by Web tests, and durable restart recovery by Runtime tests.

The [current live-provider acceptance](docs/LIVE-ACCEPTANCE.json) is **pending**. These browser/native tasks use the real engine and tools with built-in mock or local protocol-fixture model responses. Android distribution uses a debug signing certificate; iOS provides a Simulator app and an unsigned device archive, without a signed IPA or TestFlight distribution; macOS packages are not notarized. Physical-device validation, production signing and public-store publication remain separate. See [release gates and platform limits](docs/RELEASE.md).

## Read, find and reuse work

M45–M47 improves daily use of the shared workbench, following the official desktop command references listed in the [plan](docs/M45-M47-PLAN.md).

1. **Keep your place in long conversations.** New events reuse existing message and tool nodes. When reviewing earlier content, its scroll position, selected text and unchanged tool output stay in place. Switching away and back restores a loaded record's position within this page visit. Jump to latest sits inside the reading area and resumes following the end of the conversation.
2. **Find text in the current conversation.** Search loaded messages, tool names, arguments and outputs. Previous/next controls move between matching records; repeated occurrences inside one record count once. The interface shows the loaded scope. This does not search unloaded history or other conversations; the existing window contains up to 12,000 events, not 12,000 messages.
3. **Inspect recorded tool text and reuse prompts.** Parameters and outputs have separate copy and full-text controls. Strings retain their recorded text; structured values use readable JSON. The read-only dialog offers Select all and Copy, including all material actually returned by that tool. Add a previous user message to the draft without replacing existing text, or press Up in an empty composer to recall the latest loaded prompt after history catches up. Reuse never sends a task automatically.
4. **Reach available actions quickly.** The composer plus menu and command menu expose actions such as new task, find, Activity, Results, Changes and Settings. The command menu searches actions and loaded conversations. Keyboard navigation and short-screen scrolling preserve the draft; `/chain`, `/recover` and other slash-prefixed prompt text keep their existing meaning.

| Shortcut | Action |
| --- | --- |
| Ctrl / ⌘ + K | Search actions and loaded conversations |
| Ctrl / ⌘ + F | Find in the current conversation |
| Enter / Shift + Enter in Find | Next / previous matching record |
| Ctrl / ⌘ + G, with Shift for previous | Navigate Find matches |
| Up in an empty composer | Restore the latest loaded user prompt |
| Ctrl / ⌘ + Enter | Send the draft; ordinary Enter inserts a newline |

Task context remains beside the draft: environment above the input, Profile and model below it. Conversations are grouped by their actual workspace or Worker. Results and Changes use the current run identity; tool-returned diffs remain separate records rather than a combined repository diff. Opening, finding or copying a record does not execute a tool or change approval.

Reading anchors exist only in this page's memory. Home drafts and configuration use tab session storage; pins, group collapse, layout and recent configuration belong to this browser origin. They are not cross-device preferences, and desktop instances use a changing local address. If a submission acknowledgement is lost, the interface checks the original receipt without sending again. See the [client guide](docs/CLIENTS.md) for history, state and recovery.

## Interface previews

The gallery contains **18 original captures** from release source `2705257443b36020df41c4625f28ab5ceaeb837d` / run `51565562404`: 12 Web views and six native applications. All were visually reviewed and archived byte for byte, retaining their dimensions and OS framing. The real service and tools use deterministic model fixtures; `live_provider=not_run`. The [capture manifest](docs/screenshots/m45/manifest.json) and [Web report](docs/screenshots/m45/web-report.json) record source identities and hashes; artifact details are in [M45–M47 acceptance](docs/M45-M47-ACCEPTANCE.md).

![EX Agent finding text while reviewing a long conversation](docs/screenshots/m45/ex-agent-desktop-reading-find-en-light.png)

![EX Agent read-only recorded tool text](docs/screenshots/m45/ex-agent-desktop-tool-full-text-en-light.png)

![EX Agent desktop workbench, Chinese dark theme](docs/screenshots/m45/ex-agent-desktop-conversation-zh-dark.png)

[Short-screen quick actions](docs/screenshots/m45/ex-agent-mobile-short-actions-en-dark.png) · [Phone conversation navigation](docs/screenshots/m45/ex-agent-mobile-conversations-zh-light.png) · [Phone exact-action approval](docs/screenshots/m45/ex-agent-mobile-approval-zh-light.png) · [Short-screen composer](docs/screenshots/m45/ex-agent-mobile-short-composer-en-dark.png)

Native task captures: [Linux x64](docs/screenshots/m45/ex-agent-linux-x64-native-workspace.png) · [Windows x64](docs/screenshots/m45/ex-agent-windows-x64-native-workspace.png) · [macOS Intel](docs/screenshots/m45/ex-agent-macos-intel-native-workspace.png) · [macOS Apple Silicon](docs/screenshots/m45/ex-agent-macos-arm64-native-workspace.png) · [Android](docs/screenshots/m45/ex-agent-android-native-task.png) · [iOS](docs/screenshots/m45/ex-agent-ios-native-task.png). Emulator/Simulator captures and fixed short browser viewports do not establish physical-device or native software-keyboard acceptance.

## Shared engine and historical evidence

[1.1.0-rc.2](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.2) completed M39–M41 using source `e7f1ee105498ba4d98b4d7fc291a057a0fb8b886` and [CI run 50704714674](https://github.com/xzcode/ex-agent/actions/runs/50704714674); its [acceptance record](docs/M39-M41-ACCEPTANCE.md) remains historical evidence. M31–M38 was delivered in [1.1.0-rc.1](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.1), with its own [acceptance record](docs/M31-M38-ACCEPTANCE.md). M42–M44 was published in [1.1.0-rc.3](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.3), with its own [acceptance record](docs/M42-M44-ACCEPTANCE.md); its platform evidence is historical.

M11–M30 is implemented in a 20-crate Rust workspace. Local/remote Workers, scoped child-agent scheduling, a Rust SDK, an authenticated HTTP API and EX Pilot's optional API integration share the same Runtime. SQLite recovery, exact-action approvals and independent task verification cover file and process operations. M01–M10 remain standalone and unchanged.

The historical **1.0.0** implementation was independently verified on OpenAI Responses / `gpt-6-luna`. Its unchanged [M30 live report](docs/M30-LIVE-ACCEPTANCE.json) records 14 model requests across Basic, Coding and Office. That evidence is bound to its tested source and does not validate rc.4 against a live model. Other providers and models retain their separately documented verification status.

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
- [Engine and client roadmap M11–M44 (中文)](docs/ENGINE_ROADMAP.md)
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
