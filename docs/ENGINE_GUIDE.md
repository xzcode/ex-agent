# EX Agent 引擎使用与实现说明（M11–M20）

当前版本为 **0.20.0**。根目录包含十二个 Rust crate；M01–M10 仍是独立教学项目。M11–M20 的代码及离线工程验收已完成，真实厂商 API smoke 仍待独立验证。当前内置工具为 `add`、`multiply`、`uppercase`；文件、Shell、MCP 等能力按 [ENGINE_ROADMAP.md](ENGINE_ROADMAP.md) 后续实施。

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

未知工具结果的检查先于工具预算，所以耗尽预算不能清掉未决状态。显式 `/abandon` 可以结束普通暂停及纯工具的未知任务；未知受限副作用仍拒绝放弃，需要未来执行后端提供可信的对账/解决流程。本阶段没有开放这类副作用工具。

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

环境检查在 Linux 上实际尝试固定的 namespace fixture，区分 unavailable、rejected、timed_out、succeeded。`--workspace` 只绑定 canonical 执行范围，不开放文件访问。路径穿越、symlink、网络 origin 等单独检查，但当前没有将动作放入可执行该边界的隔离后端，因此 `enforcement_available=false`，文件、进程、网络等受限动作全部拒绝。批准不能覆盖这个缺口。Native Rust callback 共享宿主权限，只能加载可信实现。

## 7. 代码阅读顺序与验证

| 模块 | 职责 |
|---|---|
| `agent-protocol` | 统一模型数据、工具描述、能力需求、授权与 outcome |
| `agent-core` | Runtime、Store/Provider/Executor/Policy 端口、context、events、并发准入 |
| `agent-store-sqlite` | SQLite 原子 checkpoint、事件/journal、租约与 CAS |
| `agent-tools` | 动态 Registry、离线 Schema、异步 native 工具 |
| `agent-policy` | 精确审批、workspace/network 规则、实际隔离探测 |
| `agent-provider-mock` | 不使用外部模型的场景与执行控制验收 |
| `agent-provider-http` 和四个适配器 | 原始 HTTP/SSE、厂商请求与响应、scoped replay |
| `agent-cli` | 配置、延迟凭据加载、会话查询、用户输入与事件输出 |

```sh
python3 scripts/check_architecture.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

CI 使用同一套验证，加跨进程数据库演示和环境探测。测试包含真实 SQLite、真实子进程 kill/reopen 与本机 HTTP/SSE fixture，不调用厂商 API。详细证据见 [M16-M20-ACCEPTANCE.md](M16-M20-ACCEPTANCE.md)。后续 M21 先实现真正受限的文件访问与 patch/diff，再接 M22 Shell。
