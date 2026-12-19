# EX Agent

[English](README.md) | [简体中文](README.zh-CN.md)

从基础协议和自主运行循环构建的 Rust 通用 Agent 执行引擎。

**当前开发版本：1.0.1-rc.1。** 这是已发布 **1.0.0** 之后的命令行体验改进候选版。[当前真实模型验收记录](docs/LIVE-ACCEPTANCE.json) 明确为 **pending**，检查项为空；离线 CLI 验证不构成新版本的稳定发布或真实模型验收。参见[当前发布说明](docs/RELEASE-NOTES.md)与[发布门禁](docs/RELEASE.md)。

M11–M30 已在包含 20 个 crate 的 Rust 工作区实现。历史 **1.0.0** 的 OpenAI Responses / `gpt-6-luna` Basic、Coding、Office 真实验收独立记录在原样保留的 [M30 报告](docs/M30-LIVE-ACCEPTANCE.json)：包含 14 次模型请求、工具反馈、实际失败后修复通过的代码测试及独立产物检查。这份证据绑定原被测源码，不能作为当前候选版的新验收。其他 provider 和模型的验证状态分别记录。原 M01–M10 教学项目保持独立。

本地与远程 Worker、受限子 Agent 调度、Rust SDK、认证 HTTP API 以及 EX Pilot 的结构化接入共用同一 Runtime。发布流程构建五种原生控制器目标；实际工作区执行端目前需要 Linux。

## 启动引擎

```sh
cargo run --locked -p agent-cli -- --demo --prompt /chain --events
cargo run --locked -p agent-cli -- --demo --prompt /recover
cargo run --locked -p agent-cli -- --demo
```

`/chain` 先执行 `add(100, 200)`，再把结果传给 `multiply(300, 2)`，得到 600。模型决定和用量为离线模拟，Runtime、工具和反馈链路实际运行。省略 `--prompt` 进入交互命令行。

将 [config.example.toml](config.example.toml) 复制到私有路径，填写账号可用的模型 ID，并在本机设置连接所需的凭据环境变量。程序不会自动加载 `.env` 文件。

```sh
cargo run --locked -p agent-cli -- --config /absolute/path/agent.toml --check-config
cargo run --locked -p agent-cli -- --config /absolute/path/agent.toml --connection openai
```

配置检查不会读取凭据或发起网络请求。选用非 mock 连接并提交提示词会请求实际模型 API。自定义 endpoint 需要明确的凭据环境变量；除显式允许的本机 HTTP 连接外，强制使用 HTTPS 并验证证书。

### 交互终端体验

输入与输出都连接终端，并且未指定 `--prompt` 或 `--events` 时，CLI 提供会话概览、分组帮助、易读状态与运行摘要。界面仍为普通逐行命令行，没有新增全屏 TUI。

| 操作 | 用途 |
|---|---|
| `/help` | 按对话、连接、工具审批、审计分组查看命令 |
| `/status` | 查看会话、模型、工作区、待处理任务及累计用量 |
| `/connections` | 查看已配置的连接，并标记当前连接 |
| `/switch NAME reset\|visible` | 在运行之间明确切换连接 |
| `/stats` | 查看请求、工具调用和已报告用量；缺失用量保持未知 |
| `/tools`、`/discover QUERY` | 查看活动工具与候选工具 |
| `/pending` | 完整查看待审批动作、参数、执行范围与指纹 |
| `/approve FINGERPRINT` | 批准该确切动作并恢复执行 |
| `/history`、`/events AFTER [LIMIT]` | 查看模型可见对话或持久审计事件 |
| `/say TEXT` | 明确发送以斜杠开头的正文，例如 `/say /path/to/file needs review` |
| `/exit` | 退出命令行 |

这种交互模式会就地提示拼错的斜杠命令，不把它发送给模型。选用 mock provider 时，已有 `/chain`、`/recover` 等演示命令继续有效。`/pending` 使用缩进 JSON 展示完整动作，指纹不缩短、不改写。

管道、输入或输出重定向、`--prompt` 和 `--events` 保留原有输出前缀、单行 JSON、输入语义及退出码。需要在终端读取原结构化流时使用 `--events`。EX Pilot 通过公共 API 接入，它的图形界面不依赖 CLI 文本格式。此次命令行改进的离线证据及源码范围见 [CLI-UX-VERIFICATION.md](docs/CLI-UX-VERIFICATION.md)；当前候选版验收与历史 M30 证据分别记录。

连接切换必须选择 `reset` 或 `visible`：前者清空模型上下文，后者只转移用户消息和最终可见回答；两者均不转移 provider 原始 replay 或工具记录。切换失败保留原连接及上下文。

## 保存与恢复会话

```sh
cargo run --locked -p agent-cli -- --demo --db .ex-agent/sessions.sqlite --session study --prompt /chain
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --resume study --prompt /recover
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --list-sessions
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --session study --history
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --session study --events-after 0
```

`--resume ID` 不带提示词时恢复待处理任务；空闲会话显示上次报告并进入交互。已有未完成任务时，必须先恢复或明确放弃，再提交新的任务。会话只读查询不会加载模型凭据。未使用 `--db` 时，状态只保存在当前进程内存中。

数据库应放在独立私有目录。Unix 上目录权限为 0700，文件权限为 0600；不安全的已有权限会被拒绝。用户输入、provider replay 和工具结果是私有明文状态，并非加密数据库。失败任务即使已从模型可见上下文回滚，仍可通过持久审计事件查询。

中断的工具 intent 代表**结果未知**，不能据此重新执行副作用。已保存的工具结果和完整模型响应会在恢复时被消费，不重复已完成操作。没有承诺任意外部操作都能 exactly-once 执行。

## Coding 与 Office

宿主配置、审计数据库及验收合同应放在模型可写工作区之外。真实模型任务需选择实际配置的连接；默认 mock 是确定性的纯工具教学演示。

```sh
cargo run --locked -p agent-cli -- --workspace /absolute/project --check-environment
cargo run --locked -p agent-cli -- --profile coding --workspace /absolute/project --profile-info
cargo run --locked -p agent-cli -- --config /private/host/agent.toml --connection openai \
  --profile coding --workspace /absolute/project --db /private/state/agent.sqlite --session coding-1
```

文件修改、进程和 MCP 调用需要确切动作审批。`/pending` 显示完整待批动作，`/approve FINGERPRINT` 批准该动作后恢复。重启后使用相同宿主配置和 `--db ... --resume coding-1 --approve-pending FINGERPRINT`。动作变化不能复用旧批准；没有持久存储时，需要保持交互进程运行以完成审批。

Office profile 提供实际 Markdown 和 CSV 产物工具。`--skill ID`、`--skill-manifest PATH`、`--reference PATH` 明确选择参考数据，原文在会话中冻结；新会话才加载变化后的来源。`/profile` 可查看计划与来源哈希。参考文件和服务端描述不能授予执行权限。

`--mcp SERVER` 选择配置好的服务进行连接与发现；`/discover mcp_` 列出候选，`/activate NAME...` 替换完整活动工具集，`/activate none` 清空。连接与启动是宿主动作，每次导入工具调用仍需确切审批。

`--verify /private/contracts/task.json` 在运行前冻结宿主合同，并独立检查实际文件及当前 run 的进程记录；`/verify PATH` 可做显式后续检查。退出码保持：0 为完成且所请求验证通过，1 为配置或宿主错误，2 为暂停或未成功的运行，3 为模型完成但任务验证失败。模型回答完成不等于任务验收通过。

## Worker、子 Agent 与应用接入

```sh
ex-agent-worker --config /private/worker.json --listen 127.0.0.1:7812
ex-agent --config /private/agent.toml --connection configured-model \
  --worker linux-build --profile coding --db /private/state/agent.sqlite --session remote-1
ex-agent-service --config /private/service.toml
```

Worker 将工具绑定到固定工作区，在返回结果前持久化 intent/outcome。确认丢失时结果保持 Unknown；按指纹查询不会悄悄重派操作。产物传输校验实际字节和 SHA-256。Bearer 认证监听器只绑定 loopback；跨机器使用受管理的 HTTPS endpoint 或 SSH 转发。

`agent_sdk::Engine` 提供类型化会话、运行、审批及取消接口；`Client` 与 `EventFeed` 通过有界 HTTP JSON 和持久事件游标访问相同 API。请求只能选择宿主允许的环境、连接及 profile。EX Pilot 的 `ex-agent-api` Runtime 使用该 API，不解析终端文本；EX Agent CLI 保持独立可用。

`agent_sdk::scheduler` 从宿主定义的依赖图启动独立子 Runtime，工具和预算只能收紧父级范围。只读任务可以并行，冲突操作被串行化，未确认的副作用保留资源占用。依赖结果是有界任务数据，不代表执行权限。调度器通过 Rust API 使用；HTTP v1 不接收任意调度环境。

## 验证与支持边界

```sh
python3 scripts/check_architecture.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

引擎使用原始 HTTP/SSE，自主实现运行循环，不依赖模型 SDK、MCP SDK 或已有 Agent 框架。Basic 模式提供 `add`、`multiply` 和 `uppercase`；Coding、Office 通过同一 Registry 与 Runtime 执行工作区工具。

本地文件执行需要 Linux `openat2`；进程执行另外需要 user/mount/network/IPC/PID namespaces、chroot 和 seccomp，不提供无隔离 fallback。MCP 目前为明确的 `2025-11-25` 子集：stdio 和 POST Streamable HTTP。macOS 与 Windows 控制器使用宿主配置的 Linux Worker 执行工作区操作，便携二进制不等于这些系统已有原生沙箱。

## 文档与教学项目

- [引擎使用指南](docs/ENGINE_GUIDE.md)、[架构](docs/ARCHITECTURE.md)、[M11–M30 路线](docs/ENGINE_ROADMAP.md)
- [API 与 SDK](docs/api.md)、[Worker](docs/workers.md)、[子 Agent 调度](docs/scheduler.md)
- [M26–M30 验收与限制](docs/M26-M30-ACCEPTANCE.md)、[构建与发布门禁](docs/RELEASE.md)
- [本地执行](docs/local-execution.md)、[MCP](docs/mcp.md)、[Profile 与产物验证](docs/profiles.md)
- [存储与恢复](docs/storage.md)、[上下文与事件](docs/context.md)、[工具与权限](docs/tools-policy.md)
- Provider：[OpenAI Responses](docs/provider-openai.md)、[Claude](docs/provider-anthropic.md)、[Chat Completions](docs/provider-chat.md)、[Gemini](docs/provider-gemini.md)
- [学习与项目路线](ROADMAP.md)、[M01](lessons/m01/README.md) 至 [M10](lessons/m10/README.md) 的独立课程

运行 M10 教学实现：

```sh
cargo run --manifest-path lessons/m10/Cargo.toml -- --demo --trace --events
```

课程的离线模型决定和用量为模拟，Rust 工具与流程实际执行。课程真实 API 路径的验证状态与生产引擎分开记录，不把引擎的 M30 证据套用到冻结课程。
