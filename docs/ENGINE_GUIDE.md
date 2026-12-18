# EX Agent 引擎使用与实现说明（M11–M15）

当前版本为 0.15.0。根目录已是独立 Rust workspace，M01–M10 继续保留为独立教学项目。本文说明已实现范围；未来功能仍以 [ENGINE_ROADMAP.md](ENGINE_ROADMAP.md) 为准。实际模型 API 验收见 [M11-M15-ACCEPTANCE.md](M11-M15-ACCEPTANCE.md)。

## 1. 启动与离线演示

安装 stable Rust，在仓库根目录执行：

```sh
cargo run --locked -p agent-cli -- --demo --prompt /chain --events
cargo run --locked -p agent-cli -- --demo --prompt /recover
cargo run --locked -p agent-cli -- --demo
```

`/chain` 使用真实 Rust 工具执行 `add(100,200)`，再把返回的 300 交给 `multiply(300,2)`，最后得到 600。Mock 只模拟模型决策、文本与 token 用量；工具、Runtime、反馈与预算都执行真实代码。`/recover` 先生成错误类型参数，再根据错误反馈修正。

| 演示 | 验证内容 |
|---|---|
| `/chain` | 两个有依赖的工具与三次模型请求 |
| `/recover` | 参数验证失败、工具错误反馈、后续修正 |
| `/retry-after-tool` | 重试下一次模型请求，已执行的工具不重跑 |
| `/retry-exhausted` | 达到重试或请求次数上限后停止 |
| `/loop` | 持续请求工具，达到配置上限后停止 |
| `/duplicate` | 重复调用 ID 不再次执行 |
| `/unknown` | 未暴露工具被拒绝，错误送回模型 |
| `/quota` | 额度错误终止，不无限重试 |
| `/refuse`、`/truncated`、`/incomplete` | 拒绝、输出截断、不完整响应的不同状态 |
| `/missing-usage` 配合 `--max-tokens` | 用量未知时阻止下一步 |

## 2. 配置真实模型连接

复制根目录 `config.example.toml` 为仓库之外的私有配置，填入自己账号实际可用的模型 ID。示例里的 `YOUR_*_MODEL` 是占位符，不代表已验证或推荐的模型。连接地址、厂商协议与模型能力必须一致。

```sh
cargo run --locked -p agent-cli -- --config /absolute/path/agent.toml --check-config
cargo run --locked -p agent-cli -- --config /absolute/path/agent.toml --connection openai
```

`--check-config` 验证配置结构、所选连接与地址策略，不读取密钥，不访问模型，不验证模型是否在账号中可用。选择非 Mock 连接并输入提示词会发起真实 HTTP 请求，可能产生费用。凭据从本机环境变量读取；程序不会自动读取 `.env`。

| Provider 值 | API 协议 | 默认地址 | 默认密钥变量 |
|---|---|---|---|
| `mock` | 本地确定性演示 | 无 | 无 |
| `openai_responses` | OpenAI Responses | `https://api.openai.com/v1/` | `OPENAI_API_KEY` |
| `anthropic` | Claude Messages | `https://api.anthropic.com/v1/` | `ANTHROPIC_API_KEY` |
| `chat_completions` | 声明兼容范围的 Chat Completions | `https://api.openai.com/v1/` | `OPENAI_API_KEY` |
| `gemini` | Gemini streamGenerateContent | `https://generativelanguage.googleapis.com/v1beta/` | `GEMINI_API_KEY` |

省略整个 HTTP 配置或者只写 timeout 等部分字段时，仍使用对应厂商的默认地址。自定义地址的 origin（协议、主机、端口）发生变化，必须明确填写 `api_key_env`，不会自动把官方密钥发送到另一个地址。

默认要求 HTTPS、有效证书，禁止跟随重定向；地址不接受用户名、密码、query 或 fragment。HTTP 只在显式 `allow_insecure_localhost = true` 且目标为 loopback 时允许。`unauthenticated = true` 仅适用于显式配置的本地 Chat Completions 服务。没有跳过证书验证的选项。

配置可选 `[connections.NAME.capabilities]`，声明 `streaming`、`tools`、`parallel_tool_calls` 和 `max_output_tokens`。声明只能收紧适配器能力，不能让不支持的功能变为支持。无工具模型使用 CLI 的 `--no-tools`；显式输出上限超过能力时，在发送请求前拒绝。未指定输出上限时会下发配置的模型上限。

Claude 的 API 版本由 `api_version` 设置；本次根据官方文档采用 `2026-10-21`。它属于 replay scope，版本不同不能直接重放旧内容。各适配器的协议细节、官方来源与限制分别见 [OpenAI](provider-openai.md)、[Claude](provider-anthropic.md)、[Chat Completions](provider-chat.md)、[Gemini](provider-gemini.md)。

## 3. 会话与连接切换

交互命令：

```text
/connections
/tools
/stats
/reset
/switch claude reset
/switch gemini visible
/exit
```

`reset` 清空上下文；`visible` 只保留用户消息与最终可见回答。两种方式均不跨连接传递原始 replay、工具阶段消息、工具调用 ID、工具结果或厂商推理状态。`visible` 是有损的会话转换，不承诺保留工具依据；需要完整事实的任务应重新提供材料。

切换仅在运行间进行。目标能力与当前工具/输出配置先通过检查，再修改模型和历史；失败会保留原连接与上下文。存在未完成工具调用时拒绝切换。普通 Rust 调用还通过 `&mut Runtime` 的独占借用避免运行中替换 Provider。

`/reset` 和切换不清空进程内累计统计及调用去重记录。退出进程后目前不能恢复，这部分属于 M16。终止或失败会回滚本轮对话上下文，已发生的请求统计与工具记录不会回滚。

## 4. Runtime 控制与状态

```sh
cargo run --locked -p agent-cli -- --demo --prompt /loop --max-attempts 5
cargo run --locked -p agent-cli -- --demo --prompt /chain --max-tokens 70 --max-output-tokens 40
```

默认每次 run 最多 12 次实际模型请求，每个逻辑步骤最多重试 2 次，均可修改。重试计入请求预算。HTTP 连接阶段的可重试失败、明确的暂时服务器错误及已识别限速错误可以有限退避；中途断流、参数/认证错误、quota 与未知限速原因不会盲目重试。工具执行与模型请求重试分开。

`max_reported_tokens` / `--max-tokens` 是本轮已报告用量的停止阈值，不是计费硬上限。输入 token、隐藏推理、未知请求用量都可能让真实用量超过阈值。正常最终回答已经返回时可以完成本轮；达到阈值后不再启动请求或需要后续反馈的工具。用量不完整时也停止继续工作。

流式 usage 是快照时，只采用最后一个快照，不逐条相加。缓存输入和推理 token 作为子项，不二次加到总量。取消时保留已观察的最后用量：`unreported_attempts` 表示没有完整总量，`incomplete_usage_attempts` 表示中断请求只有部分已报告数据。统计不能当作供应商账单。

Ctrl-C 取消当前模型请求；共享 HTTP 层有可配置的总请求 timeout、单 SSE 事件大小和整响应大小限制。目前工具为短时间同步纯函数，不提供外部进程取消。

| 报告状态 | 含义 |
|---|---|
| `completed` | 模型正常给出最终回答；不等于业务任务通过独立验收 |
| `stopped` | 请求/用量预算、输出上限、不完整响应或未知停止原因 |
| `refused` | 模型明确拒绝 |
| `cancelled` | 本地取消 |
| `failed` | 网络、协议、无效能力、重复调用等失败 |

`--events` 显示带 session、run、step、attempt、sequence 的版本化 Runtime 事件。默认文本模式显示流式文字及最终报告。事件可能含用户文本或工具参数，不应公开包含私人内容的运行日志；opaque replay 和密钥不进入常规事件。

## 5. 代码阅读顺序

| 模块 | 职责 |
|---|---|
| `agent-protocol` | 统一请求、响应、工具、usage、错误、replay scope 与事件 |
| `agent-core` | Provider/Executor 端口、有界循环、重试、预算、去重、切换 |
| `agent-tools` | 可注册的 native 纯工具；本地校验参数 |
| `agent-provider-mock` | 确定性场景与核心运行验收 |
| `agent-provider-http` | 原始 reqwest 请求、认证边界、SSE 字节解码 |
| 四个厂商适配器 | JSON 编解码、终态与 usage 映射、完整原始回放 |
| `agent-cli` | 配置、组装、输入输出、Ctrl-C 与命令 |

Core 不依赖 reqwest、厂商适配器、厂商 JSON、API Key 或终端 IO。相同 Runtime 与 ToolRegistry 在四种适配器的本机 HTTP fixture 中运行，不复制循环。所有依赖都是 Rust 通用库，没有模型 SDK 或 Agent 框架。

工具目前只提供 add、multiply、uppercase，注册时拒绝不支持的 Schema；支持严格平面 object、必填 integer/string，拒绝额外字段、重复参数键、错误类型及 i64 溢出。`PureTool` 是可信 Rust 扩展接口，不能把它当作隔离不可信插件的沙箱。完整 Schema、动态发现、权限与副作用工具在后续里程碑实现。

## 6. 验证命令

```sh
python3 scripts/check_architecture.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

默认测试只使用确定性 fixture 和本机 HTTP 服务，不调用厂商 API。GitHub Actions 使用同一套验证，并运行 `/chain`、`/recover` 与配置检查。原十课源码及 workflow 保持原样。
