# M16–M20 工程验收记录

日期：2026-12-18。版本：0.20.0。基线：M11–M15 的 `6aa24dd7da95db94e2f0bdd6d74e6bb16c36f718`。范围：独立 Rust 通用引擎；不修改冻结的 M01–M10 课程和旧课程 CI。

本记录区分已实现代码、真实本机执行验证及外部模型 API 验收。Rust 工具、SQLite、操作系统子进程与本机 HTTP fixture 实际运行；厂商模型响应由 fixture 提供。未加载真实模型凭据，未进行真实厂商 API 调用。

## 1. 里程碑结果

| 里程碑 | 完成内容 | 实际验收依据 |
|---|---|---|
| M16 | Session/Run/Turn/Step/Attempt、SQLite snapshot/事件/journal、租约与 CAS、重启恢复 | 真实子进程在提交边界被结束后 reopen；历史/replay/统计恢复、完成结果不重跑、未知结果保持阻断 |
| M17 | 上下文估算、窗口预留、完整回合裁剪、带来源的提取摘要、稳定前缀 | 用户原文与错误反馈保留；tool-call/result 不拆开；完整 replay 原样保留；必要材料过大则明确停止 |
| M18 | 版本化事件、订阅、取消、模型/工具/run 超时、请求/工具/token 预算、共享并发准入 | async 等待可调度；取消和恢复不重跑完成工具；Lagged 游标；排队取消不联系模型；错误决定可恢复 |
| M19 | 异步 NativeTool、动态目录与活动快照、离线嵌套 Schema、结构化 outcome、发现 | 不活动工具和坏参数零 dispatch；注销与替换阻断旧 revision；发现不自动激活；重复 key/不支持 schema 拒绝 |
| M20 | 精确动作审批、过期与撤销、workspace/network 边界、实际隔离探测 | 参数/执行身份/环境绑定；路径逃逸/注入被拒绝；获批也不能绕过缺少隔离 executor 的事实 |

这些是工程验收结果，不代替用户对课程知识的学习确认。M21 文件工具和 M22 Shell 执行器尚未开放。

## 2. 恢复测试中的关键窗口

测试并非只序列化一个内存对象：子进程运行实际 Runtime、ToolRegistry 和 SQLite，提交到指定边界后由父进程强制退出，再启动新的 Runtime 从数据库继续。

| 提交后中断位置 | 必须满足的结果 |
|---|---|
| 用户输入与 RunStarted | 输入有不可变归档，run/turn 不重新编号 |
| RequestingModel | 之前 attempt 的真实成本不可知，计入 unknown usage；不是免费重试 |
| UsageUpdated | 最后 usage 快照保留并标为 incomplete；token 预算下停止继续请求 |
| ModelReturned | 完整响应直接消费，provider 调用计数不增加 |
| ModelFailed | 保存错误及后续决定；nonretryable 和已耗尽 retry 不能因重启变成新请求 |
| RetryWaiting | 保留原 logical step、active tools、重试次数与退避截止时间 |
| 工具 Intent | 恢复为 Unknown；即使 max_tool_calls 已耗尽，也不能清掉 pending 状态或执行工具 |
| 工具 outcome | 已保存的反馈用于下一请求，真实工具执行计数不增加 |
| 失效 revision 或 lease | 在后续模型/工具执行前拒绝；脏 Runtime 必须重新打开会话 |
| 失败回滚及 reset | 原始 UserMessage、ModelTurnReceived/replay 和执行记录仍可查询 |

`RunFinished`、最终报告与 checkpoint 清除同事务。`RunPaused` 保留 pending；已完成工具结果、对应反馈和 `ToolFinished` 同事务。事件发布给 UI 前已经提交。

## 3. 校验命令与结果

以下检查在根 workspace 执行：

```sh
python3 scripts/check_architecture.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

最终测试统计：**171 passed，0 failed，0 ignored**。格式、编译、Clippy（`-D warnings`）和架构检查全部退出 0。

| 测试范围 | 通过数 |
|---|---:|
| CLI（单元、原有 HTTP fixture、跨进程持久化） | 22 |
| Core context / events | 15 |
| Permission policy | 10 |
| HTTP/SSE 与四个厂商适配器合同 | 54 |
| Mock Runtime 原有回归与新增控制集成 | 24 |
| SQLite 单元与真实 kill/reopen 集成 | 37 |
| Registry 与 Schema | 9 |
| **合计** | **171** |

架构检查要求十二个 engine crate、Core 不依赖 HTTP/厂商 wire JSON/凭据/终端 IO，十个 lesson 仍各自是独立 workspace。

验收文件包括：

- `agent-core/tests/context.rs`、`events.rs`：上下文和订阅/准入。
- `agent-provider-mock/tests/runtime.rs`、`runtime_controls.rs`：原有循环回归，以及异步/取消/超时/审批/动态工具的实际 Runtime 链。
- `agent-store-sqlite/src/tests.rs`、`tests/runtime_recovery.rs`：事务、租约、文件边界和强制退出恢复。
- `agent-tools/src/tests.rs`、`schema.rs`：嵌套校验、快照与 dispatch 边界。
- `agent-policy` tests：审批、路径、网络及真实 namespace fixture。
- `agent-cli/tests/persistence.rs`：真实 SQLite 与 CLI 跨进程使用；缺失模型凭据时仍可查询会话。
- 四个 provider 原有本机 HTTP/SSE 合同测试继续运行。

## 4. 可直接复现的 CLI 验收

```sh
cargo run --locked -p agent-cli -- --demo --db .ex-agent/acceptance.sqlite --session acceptance --prompt /chain
cargo run --locked -p agent-cli -- --db .ex-agent/acceptance.sqlite --resume acceptance --prompt /recover
cargo run --locked -p agent-cli -- --db .ex-agent/acceptance.sqlite --list-sessions
cargo run --locked -p agent-cli -- --db .ex-agent/acceptance.sqlite --session acceptance --history
cargo run --locked -p agent-cli -- --db .ex-agent/acceptance.sqlite --session acceptance --events-after 0
cargo run --locked -p agent-cli -- --check-environment
cargo run --locked -p agent-cli -- --config config.example.toml --check-config
```

本机实测第一轮 run/turn=1 完成两次工具调用得到 600；第二轮跨进程打开同一 session，run/turn=2 完成参数错误反馈与修正，得到 300。两轮各三次模型请求，查询得到 61 条连续持久化事件，最后游标 61。配置检查成功；本环境 namespace 探测中 bubblewrap 被拒绝、unshare 成功，但执行隔离仍报告 false。run/turn 与 sequence 持续递增；Mock/Gemini 自生成的 call ID 已改用 UUID，避免进程计数器重新开始造成错误去重。

CLI 实际提供 session/resume/list/history/events、discover/activate、abandon、workspace/environment 入口。只读查询不读取 provider credentials；live provider 到首次 generate 才加载凭据。`--resume` 不成功时返回退出码 2。

CI 的 `engine.yml` 包含格式、编译、Clippy、全部测试、工具 demo、配置检查、跨进程保存/查询和环境探测。具体提交及 Actions 运行链接在本批交付消息中记录，不以本文件预先声称远端任务成功。

## 5. 当前明确边界

- **没有真实厂商 API 验收。** OpenAI、Claude、Chat Completions、Gemini 的本机 fixture 与真实 API 成功是不同证据。
- **没有开放外部副作用。** 内置工具仍为三个纯函数。Native Rust callback 是可信宿主代码，拥有宿主进程权限；不能加载不可信插件并声称有沙箱保护。
- **隔离探测与执行隔离分开。** 实际 namespace fixture 的成功不代表动作被隔离。M20 的 `enforcement_available` 仍为 false，文件/进程/网络动作拒绝，审批不能覆盖缺口。
- **数据库不是加密仓库。** Unix 私有文件权限得到验证；同操作系统账户和恶意文件系统竞态不在权限位保护能力之内。活动 SQLite WAL 数据库只支持满足本地语义的文件系统。
- **上下文采用估算和提取。** 不宣称精确 tokenization、计费硬上限、语义无损总结或缓存必定命中。失败任务归档保留，但不会自动进入下一任务的模型上下文。
- **不承诺任意外部操作 exactly-once。** Intent 与结果之间中断必须保留 Unknown。M20 的未知受限副作用不能由 abandon 绕过，也尚无通用外部对账解决 API。
- **并发基础有边界。** `RunLimiter` 控制不同 Runtime 并发；同一模型响应的多工具按顺序执行。多 Worker/子 Agent 调度仍在后续阶段。
- **宿主配置可调整。** 重试在配置不变时保持完整请求一致；跨进程更改 output/context 配置可以改变下一请求。保存的工具反馈、活动快照及 ID 仍保留。批准保存在内存，重启需要新的可信宿主授权。
- **优先正确性。** 当前为每次事件提交完整 session snapshot；很长会话会带来存储开销。增量存储、归档保留策略和更强执行隔离属于后续工程工作。

## 6. 下一步

M21 实现受限文件读写、目录/代码搜索、patch 和 Diff。执行器需使用真正约束作用域并避免文件路径竞态的手段，将实际操作接入本批已有的授权、intent/outcome、恢复与事件链。之后 M22 再加入受限 Shell、进程、Git、构建与测试。
