# EX Agent 引擎使用与实现说明（M11–M30）

当前版本为 **1.0.0**。OpenAI Responses / `gpt-6-luna` 已通过独立真实模型验收，具体证据和支持范围见 [M26–M30 验收记录](M26-M30-ACCEPTANCE.md)。根目录包含二十个 Rust crate；M01–M10 仍是独立教学项目。Basic 模式保留三个纯工具；Coding/Office 增加受限工作区访问、隔离 Shell/PTY/Git、项目/Skill 资料及真实产物工具。MCP、Local/Remote Worker、子 Agent 调度、Rust SDK 和 HTTP API 通过同一 Runtime 接入。

本地文件及进程执行要求 Linux 隔离后端；macOS/Windows 可运行控制端并连接已配置的 Linux Remote Worker。安装包、服务配置与兼容边界见 [发布与部署说明](RELEASE.md)。

## 1. 启动与离线演示

在仓库根目录运行：

```sh
cargo run --locked -p agent-cli -- --demo --prompt /chain --events
cargo run --locked -p agent-cli -- --demo --prompt /recover
cargo run --locked -p agent-cli -- --demo
```

`/chain` 执行 `add(100,200)`，再把 300 反馈给模型，随后执行 `multiply(300,2)`，最终返回 600。Mock 模拟模型决策、文本和 token 用量；Runtime、Rust 工具、参数检查及反馈真实执行。Mock 的调用 ID 使用 UUID，跨进程恢复不会因进程内计数器归零与旧日志冲突。

| 场景 | 验证内容 |
|---|---|
| `/chain` | 依赖工具调用与三次模型请求 |
| `/recover` | 参数校验失败，反馈后修正；坏参数不进入工具实现 |
| `/retry-after-tool` | 重试模型请求，已完成工具不重跑 |
| `/retry-exhausted`、`/loop` | 重试或请求预算耗尽 |
| `/duplicate` | 重复调用 ID 被阻止 |
| `/unknown` | 未暴露工具被拒绝 |
| `/quota` | 额度错误终止，不无限重试 |
| `/refuse`、`/truncated`、`/incomplete` | 拒绝、截断和不完整响应分别处理 |
| `/missing-usage` 配合 `--max-tokens` | 未知用量不能当作零继续工作 |

## 2. 会话保存、重启与审计

```sh
cargo run --locked -p agent-cli -- --demo --db .ex-agent/sessions.sqlite --session study --prompt /chain
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --resume study --prompt /recover
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --list-sessions
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --session study --history
cargo run --locked -p agent-cli -- --db .ex-agent/sessions.sqlite --session study --events-after 0
```

`--db` 开启 SQLite 持久化；省略时仅保存在内存。`--session ID` 创建或打开会话，`--resume ID` 要求会话已经存在。恢复自动选择原 connection，并核对 model 与执行环境；改变了模型或工作区的配置不能冒充原会话。

无新 prompt 的 `--resume ID` 会实际恢复 pending run；idle 会话显示上一报告后进入交互。存在 pending run 时，新 prompt 会被拒绝，必须先 `/resume` 或 `/abandon`。退出码为 0 表示成功，2 表示运行停止/拒绝/取消/失败；配置或命令错误为 1。

数据库应位于独立的私有目录。Unix 下新目录为 0700，数据库为 0600；已有目录或文件权限过宽会被拒绝，不会修改其他目录的权限。数据库、WAL、SHM 等状态不应加入 Git；`.ex-agent/` 已忽略。这是私有明文存储，不是数据库加密，具体边界见 [storage.md](storage.md)。

### 恢复依据

| 已持久化的状态 | 重启后的行为 |
|---|---|
| 普通完成的会话 | 恢复 model-visible history、原始 replay、统计、去重与执行 ID |
| `RequestingModel` | 上一请求结果未知；记录未知/不完整用量，再按预算决定是否可重试 |
| `ModelReturned` | 消费已保存的完整模型响应，不再次请求模型 |
| `ModelFailed` | 消费已保存错误，按原步骤处理终止/重试；不因崩溃把错误当成新任务 |
| `RetryWaiting` 事件后的 checkpoint | 保留重试次数、活动快照与退避截止，重启也等待剩余时长 |
| 工具 intent，没有确定 outcome | 转为 Unknown 并暂停；不把它当作失败重做 |
| 工具 outcome 与反馈已提交 | 继续下一步，不重复工具 |
| `RunPaused` | 保留同一 run/turn 和未完成 checkpoint |
| `RunFinished` | 报告与终态已原子提交，再次 resume 不重新执行 |

未知工具结果的检查先于工具预算，所以耗尽预算不能清掉未决状态。显式 `/abandon` 可以结束普通暂停及纯工具的未知任务；未知受限副作用仍拒绝放弃，需要未来执行后端提供可信的对账/解决流程。当前已开放实际文件、进程和 MCP 工具，但尚无通用外部对账接口；未知副作用仍需宿主检查实际结果，不可自动重跑。

### 两种历史

`/history` 展示下一次模型请求可使用的原始语义历史。失败或显式放弃的任务按既有规则回滚这一轮上下文，不自动成为下一任务的输入。

`/events AFTER [LIMIT]` 及 `--events-after N` 查询不可变持久化归档。`UserMessage` 保存用户原文；`ModelTurnReceived` 保存完整模型响应与 scoped replay；`ToolFinished` 保存反馈。工具 journal 另外保存 intent、实际授权与 outcome。失败、拒绝、截断、放弃或 `/reset` 不会删除这些记录。事件页最多 1000 条，返回游标后可继续读取。

事件归档包含私人文本、工具参数和 opaque replay，按数据库的私有状态处理。API 密钥不写入 session snapshot。只读会话/事件查询不需要模型凭据；交互中的本地查询也不会触发凭据加载。

## 3. 模型连接与切换

复制 [config.example.toml](../config.example.toml) 到私有位置，填入自己账号实际可用的模型 ID：

```sh
cargo run --locked -p agent-cli -- --config /absolute/path/agent.toml --check-config
cargo run --locked -p agent-cli -- --config /absolute/path/agent.toml --connection openai
```

`--check-config` 检查结构、连接及地址策略，不加载凭据、不访问模型。真实连接延迟到第一次 `generate` 才读取环境变量；程序不会自动加载 `.env`。发送 prompt 才发起模型请求。

| Provider 值 | 协议 | 默认地址 | 默认密钥变量 |
|---|---|---|---|
| `mock` | 本地演示 | 无 | 无 |
| `openai_responses` | Responses | `https://api.openai.com/v1/` | `OPENAI_API_KEY` |
| `anthropic` | Messages | `https://api.anthropic.com/v1/` | `ANTHROPIC_API_KEY` |
| `chat_completions` | 声明兼容范围的 Chat Completions | `https://api.openai.com/v1/` | `OPENAI_API_KEY` |
| `gemini` | streamGenerateContent | `https://generativelanguage.googleapis.com/v1beta/` | `GEMINI_API_KEY` |

`YOUR_*_MODEL` 只是占位符。自定义 endpoint origin 必须明确配置 credential 变量，不能自动把官方密钥发往另一个主机。默认要求 HTTPS 与有效证书、不跟随重定向；HTTP 仅接受显式启用的 loopback 连接。无跳过证书校验的开关。

`[connections.NAME.capabilities]` 可收紧 streaming、tools、parallel_tool_calls、max_output_tokens。声明不能增加适配器尚不支持的能力。无工具模型使用 `--no-tools`；输出上限超过已声明能力会在网络请求前失败。

交互使用 `/switch NAME reset` 或 `/switch NAME visible`。`reset` 清空模型上下文；`visible` 只转移用户消息和最终可见回答，不转移工具原始记录或厂商 replay。它是有损转换。切换只在 idle 时进行，预检查失败不更改当前连接和历史；持久化失败停止当前实例，重新打开数据库后继续。

`/reset` 与连接切换不清空累计统计、调用去重或持久化归档。Claude API version、Gemini thoughtSignature、OpenAI 原始 output 等约束见各 [provider 文档](provider-openai.md)。真实厂商兼容性仍需独立 live 验证。跨进程允许调整宿主的 output/context 等运行配置；这时下一次请求可能改变，保存的工具反馈与活动快照仍保留。

## 4. 上下文窗口

在配置文件中设置：

```toml
[runtime.context]
window_tokens = 32000
reserve_output_tokens = 1024
keep_recent_turns = 1
summary_max_bytes = 16384
pinned_context = ["Project reference data supplied by the host."]
```

省略 `window_tokens` 时不裁剪；仍验证工具调用/反馈顺序。估算采用 UTF-8 序列化字节与 envelope，包含工具定义及 opaque replay，并标记 `Estimated`。它偏保守，可能同时计算语义与原始回放，不是厂商 tokenizer，也不用于计费。

窗口不足时按完整用户回合生成请求副本。最近回合及工具请求/反馈组保持完整；旧用户要求、失败工具反馈及非成功模型反馈保留原文。成功最终回答允许截取，明确注明截断、来源索引和方法。必要内容仍放不下时返回 `context_overflow`，不静默丢掉约束。

这是确定性的提取摘要，没有再调用摘要模型。摘要与 pinned reference 放在普通引用数据位置，不提升到系统指令，不授予权限。固定前缀和稳定工具顺序有助于保持重复请求前缀一致，但不承诺供应商缓存命中或折扣。详细算法与边界见 [context.md](context.md)。

## 5. 运行控制、事件与并发

```toml
[runtime]
max_attempts = 12
max_retries = 2
model_timeout_ms = 120000
tool_timeout_ms = 30000
lease_ttl_ms = 30000
# run_timeout_ms = 300000
# max_tool_calls = 20
# max_reported_tokens = 10000
# max_output_tokens = 4096
parallel_tool_calls = false
```

每个 run 默认最多 12 次实际模型请求，每个逻辑步骤最多自动重试 2 次。请求重试计入预算，不重跑工具。重试决定和退避截止时间持久化，已收到的不可重试错误也不会因中途退出而再次发送。Ctrl-C 取消正在等待的请求或异步工具；超时与取消保留可恢复 checkpoint。异步 native callback 仍须遵守不阻塞执行线程和正确响应取消的宿主契约；丢弃 future 不等于终止不受控外部进程。

`run_timeout_ms` 按该 run 的开始时间计算，**包含暂停和进程停止的墙钟时间**。已过期的 run 不会因重启获得新时长；可显式调整宿主配置后恢复，或放弃任务。模型/工具单次超时独立配置。请求、工具次数、token 和时间预算都不能覆盖未知工具结果的保护。

`max_reported_tokens` 是已观察用量的停止阈值，不是账单硬上限。流式 usage 只采用最后快照；缓存/推理子项不重复相加。`unreported_attempts` 记录总量未知，`incomplete_usage_attempts` 记录中断时只有部分已报告数据；在启用 token 预算时，这两种状态都会阻止后续新请求或新工具。会话累计统计合并已终止 run；pending run 的当前统计保存在 checkpoint 和暂停报告中，不重复累计。

| 报告状态 | 含义 |
|---|---|
| `completed` | 模型给出最终回答，不代表业务任务独立验收通过 |
| `stopped` | 预算、上下文、输出上限、未知工具结果或审批等待等；由 reason 区分 |
| `refused` | 模型明确拒绝 |
| `cancelled` | 本地取消或显式放弃，由 reason 区分 |
| `failed` | 协议、网络、能力、存储等失败 |

Runtime event v2 包含 Session/Run/Turn/Step/Attempt 及会话内持续递增的 sequence。事件先持久化，再发布给 `EventHub` 和 UI。慢订阅者收到 `Lagged` 与最后游标，可从 `SessionStore::events` 补读。`RunPaused` 保留执行状态，`RunFinished` 与报告及清除 checkpoint 同事务。

Rust 宿主可用共享 `RunLimiter` 限制不同 Runtime 同时运行的数量；等待 permit 时可取消且不发模型请求。同一个 session 的写入还受 SQLite 租约和 CAS 保护。`parallel_tool_calls=true` 允许模型一次返回多项调用；**本阶段按顺序执行这些工具**，不把它解释成已经实现多工具并行调度。

## 6. 工具目录与权限

```text
/tools
/discover uppercase
/activate add multiply
/activate none
/activate add multiply uppercase
```

发现只返回候选描述，启用列表由宿主明确选择。每次请求使用固定 `ActiveToolSet`；请求过程中注销或替换工具，旧 revision 不能借当前同名实现执行。启用列表可持久化，下一次打开会话仍须匹配当前 Registry。

`NativeTool` 提供异步函数、作用类型及能力需求；`PureTool` 可适配可信同步纯函数。注册时编译离线 Draft 2020-12 的受支持 JSON Schema 子集，支持嵌套 object/array、范围、枚举、组合和条件；重复 JSON key、外部及本地 `$ref`、不支持关键词都明确拒绝。完整支持表见 [tools-policy.md](tools-policy.md)，不能把受支持子集称为完整规范实现。

执行链依次检查活动成员、注册版本、Schema、workspace/network 能力和精确动作授权，并把 intent 写入 journal。授权在执行前再次检查；实际授权记录与决定事件保存到日志。工具返回必须与原调用的 ID、name 和成功/错误状态一致，否则转为 Unknown 并暂停。

`WorkspacePolicy` 与 `ApprovalStore` 是可信宿主 API。审批绑定全部参数、工具修订、环境、工作区及执行身份，有到期和撤销；任意描述、prompt、工具结果中的“已批准”均不能授予权限。批准记录是审计数据，不是可任意反序列化后复用的签名 capability；进程重启不自动恢复内存批准。

```sh
cargo run --locked -p agent-cli -- --check-environment
cargo run --locked -p agent-cli -- --workspace /absolute/existing/project --check-environment
```

环境检查现在通过 `LocalExecutor` 实际启动完整隔离后端，并报告 `sandbox.backend / available / detail`。该探测只证明本机后端可启动，不替具体 action 授权。Coding/Office 的文件访问使用 Linux openat2；进程需要 user/mount/network/IPC/PID namespaces、chroot 和 seccomp。不可用时明确拒绝，不直接执行宿主命令。Native Rust callback 仍是可信扩展。

### Coding、Office 与审批

```sh
cargo run --locked -p agent-cli -- --config /private/host/agent.toml --connection openai \
  --profile coding --workspace /absolute/project --db /private/state/sessions.sqlite --session coding-1
# 改用 --profile office 可创建 Markdown 报告、CSV 数据。
```

宿主配置、SQLite 数据库和任务验收合同必须放在模型可写 workspace 之外。不要把整个主目录作为工作区。数据库目录依旧要求私有权限；本版本 CLI 会在启动工具前拒绝 workspace 内的这些 host 文件。

新会话加载根 AGENTS.md；`--reference relative/path`、`--skill ID` 和 `--skill-manifest .agents/skills.toml` 显式选择其他引用。`/profile` 或 `--profile-info` 可查看来源与 hash。项目文件只影响给模型的参考内容，不能增加权限。ProfilePlan 存入不可变 host_data，重启仍使用原内容；变更资料、Profile、工具链 scope 时应新开会话。

`/pending` 显示具体 tool、参数、workspace、requirements 和 fingerprint。`/approve FINGERPRINT` 只批准该动作并继续；没有“模型自行同意”或默认全部批准。无 DB 时必须在同一交互进程中审批。持久化任务退出后可以执行：

```sh
cargo run --locked -p agent-cli -- --config /private/host/agent.toml \
  --db /private/state/sessions.sqlite --resume coding-1 --approve-pending REVIEWED_FINGERPRINT
```

Profile 配置、Skill 选择、只读运行时根及所选 MCP 服务名可从原会话恢复。MCP endpoint 定义仍来自原 host config。不同执行配置在连接服务器之前拒绝。内存批准不跨进程继承，每次仍须显示并提交当前 exact fingerprint。`/activate` 替换完整活动工具集合，不能启用当前 host Profile 范围外的工具。

### MCP 与独立任务验收

配置 MCP 不会自动连接；`--mcp SERVER` 明确选择服务器。连接后通过 `/discover mcp_` 查目录，再 `/activate NAME...` 显式启用。工具仍需审批；本地 stdio server 的启动本身是宿主对所选配置的授权动作。协议固定为 MCP 2025-11-25 的 stdio / POST Streamable HTTP 子集，详细限制见 [mcp.md](mcp.md)。

`--verify /private/contracts/task.json` 在执行前读取并冻结验收合同，完成后检查真实文件和当前 run 的命令证据。`/verify PATH` 是宿主主动触发的一次重新检查。合同支持文件 SHA-256、文本、Markdown 格式、CSV 列名/行数/整数列总和，以及 exact shell/git 参数、退出码与 stdout 条件；只读取真实产物，不凭模型最终回答判定。

退出码：0 表示 run Completed 且所要求的验收通过；1 为配置或宿主错误；2 为暂停/停止/失败；3 为 run Completed 但任务验收失败。`VerificationReport` 与 `RunReport` 独立展示其判断，当前验收报告输出到 CLI，不冒充新的持久化 Runtime 事件。

文件/进程 API 详见 [local-execution.md](local-execution.md)，Profile、Skill manifest、Office 工具和合同示例见 [profiles.md](profiles.md)。Office 当前真实格式为 Markdown/CSV，不是 DOCX/XLSX/PPTX。

## 7. 代码阅读顺序与验证

| 模块 | 职责 |
|---|---|
| `agent-protocol` | 统一模型数据、工具描述、能力需求、授权与 outcome |
| `agent-core` | Runtime、Store/Provider/Executor/Policy 端口、context、events、并发准入 |
| `agent-store-sqlite` | SQLite 原子 checkpoint、事件/journal、租约与 CAS |
| `agent-tools` | 动态 Registry、离线 Schema、异步 native 工具 |
| `agent-policy` | 精确审批、workspace/network 规则、enforcing boundary 绑定 |
| `agent-executor-local` | Linux dirfd 文件操作及真正隔离的进程/PTY/Git |
| `agent-mcp` | 原生 MCP stdio/HTTP、发现、schema/结果转换和连接生命周期 |
| `agent-profiles` | Coding/Office 配置、项目/Skill 资料、实际办公产物和独立验收 |
| `agent-worker` | 固定执行目录、远程认证、持久化 intent/outcome、取消及产物校验 |
| `agent-scheduler` | 独立子 Runtime、依赖图、预算收紧、资源租约与显式恢复 |
| `agent-host` | CLI/SDK 共享配置、Profile/Worker 组装与凭据加载 |
| `agent-sdk` | 嵌入式 Engine、会话准入、持久化任务及 HTTP Client |
| `agent-service` | HTTP API v1、Bearer、主机 allowlist、事件游标与精确审批 |
| `agent-provider-mock` | 不使用外部模型的场景与执行控制验收 |
| `agent-provider-http` 和四个适配器 | 原始 HTTP/SSE、厂商请求与响应、scoped replay |
| `agent-cli` | 命令行参数、会话查询、用户输入与事件输出 |

```sh
python3 scripts/check_architecture.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

CI 使用同一套验证，加跨进程数据库演示、环境探测与五个平台的原生构建。测试包含真实 SQLite、子进程 kill/reopen、本机 HTTP/SSE fixture、真实 Remote Worker 文件写入与 API 恢复，不调用厂商 API。详细证据见 [M26–M30 验收记录](M26-M30-ACCEPTANCE.md)；真实模型测试单独记录，不以 fixture 结果替代。

## 8. Worker、子 Agent 与应用集成

`--worker NAME` 从宿主配置的 `[workers.NAME]` 选择远程执行环境，不能同时指定本地 `--workspace`。远程 Worker 启动时固定 workspace、工具目录和私有状态位置；模型无法选择任意主机或改变工具范围。配置与部署见 [workers.md](workers.md)。

子 Agent 使用 `agent_scheduler::Scheduler`，也可经 `agent_sdk::scheduler` 引用。可信宿主配置模型与执行环境，子任务只能缩小工具和预算范围。依赖结果是带来源的引用数据，不是新授权；相同物理工作区的副作用执行受持久化资源租约约束。审批、Unknown 与失败都保留为独立状态，不自动当作“完成”。示例和恢复约束见 [scheduler.md](scheduler.md)。

Rust 嵌入方使用 `agent_sdk::Engine`；外部应用使用 HTTP API v1。服务端配置允许的 connection、profile、workspace 和 worker；客户端提交结构化请求并拉取单调事件游标。HTTP API 版本为 1，内层 RuntimeEvent 版本为 2，二者分别演进。详见 [api.md](api.md)。

EX Pilot 的 `ex-agent-api` Harness 直接消费这些接口，提交或拒绝当前 fingerprint、处理取消并保存恢复信息。CLI 保持独立入口；`--version` 显示版本，交互命令 `/status` 显示当前会话、环境、待审批动作与运行统计。发布部署见 [RELEASE.md](RELEASE.md)。
