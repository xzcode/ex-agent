# M11–M15 实施与验收记录

日期：2026-12-18（Asia/Kuala_Lumpur）。实施基线：`db30d8f3a9a69ad87eafa3bf7c82735d98f94765`。

## 结论与交付

M11–M15 的引擎代码和离线工程验收完成。实现十个 crate、四类原始 HTTP/SSE 模型适配器、多连接 CLI、通用 Runtime 和本地纯工具。模型 SDK 与 Agent 框架未引入；M01–M10 源码和原有 workflow 未修改。外部模型 API smoke 未执行，单列为待验收。

| 里程碑 | 交付 | 关键证据 |
|---|---|---|
| M11 | protocol/core/mock/tools/CLI；root Cargo.lock；原课程排除 workspace | `/chain` 实际执行两工具得到 600；错误反馈、重试、预算、去重、取消、模块边界 |
| M12 | OpenAI Responses 与共享字节 SSE 解码、HTTP 传输 | 本机 HTTP 三请求闭环；完整 response 门控；reasoning encrypted_content 与 phase 回放 |
| M13 | Claude Messages | 本机 HTTP 两请求闭环；tool_use/tool_result；thinking/signature 原样回放；用量缓存归一化 |
| M14 | Chat Completions compatible | 本机 HTTP 三请求闭环；分片参数、finish_reason、DONE、usage；显式参数兼容矩阵 |
| M15 | Gemini 与多连接配置/安全切换 | 本机 HTTP 两请求闭环；functionResponse/thoughtSignature；凭据地址隔离；切换失败保持上下文 |

## 验证类型与结果

本地验证使用 Linux、Rust stable 1.100.1。根 workspace 的 fmt、check、Clippy（所有 targets、warnings 视为错误）以及测试均通过；CLI `/chain`、`/recover`、配置检查可直接运行。根工作区冻结边界脚本检查十个旧课仍是独立 Cargo 项目，Core 不含厂商/HTTP/凭据/终端依赖。

测试共 **89 项通过，0 失败**，包括 CLI、统一 Runtime、四个适配器、HTTP/SSE 与工具。它们使用人工构造且明确标记的协议 fixture；签名、加密内容、响应 ID 和认证测试值均是假值。测试服务只监听本机 loopback，不调用模型厂商。

GitHub Actions 的 `Engine M11-M15 offline verification` 使用相同命令，另外运行真实本地工具演示和配置检查。远程运行结果以对应提交的 Actions 状态为准，不把本地通过替代远程通过。

```sh
python3 scripts/check_architecture.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked -p agent-cli -- --demo --prompt /chain --events
cargo run --locked -p agent-cli -- --demo --prompt /recover
cargo run --locked -p agent-cli -- --config config.example.toml --check-config
```

### 关键失败路径

- 任意 SSE 字节分块、UTF-8、CR/LF/CRLF、BOM、多 data 字段、事件大小限制。
- 工具参数 delta 或 block/item done 后断开，不执行工具；失败、输出截断、拒绝与正常终态分开。
- 工具名称必须在 active set；参数对象不允许重复键、额外字段、错误类型和 i64 溢出。
- 模型请求重试不重跑上一次成功工具；重复调用 ID 不执行两次。
- 取消保留最后一个已报告 usage 快照，标记不完整；累计快照不重复求和，未知用量不当作零。
- 已报告 token 阈值不能充当硬计费上限；未知/不完整用量阻止预算下的后续操作。
- Provider replay 必须匹配厂商、连接、模型、会话和协议版本；跨厂商切换只保留显式选择的可见文本。
- 切换先校验能力，再替换状态；无工具目标或超限输出配置被拒绝时，原连接/历史保留。
- 配置只允许密钥环境变量名；自定义 origin 不自动复用官方密钥；部分 HTTP 配置保持厂商默认地址；静态错误不回显服务端敏感内容。
- CLI 流文本与最终权威回答不一致时，补充显示最终回答，避免只留下中间说明。

## 当前实装与长期设计的差异

本轮保持最小接口：SessionStore、SQLite checkpoint、完整跨进程 Run/Turn/Step/Attempt 标识、context 管理、完整 JSON Schema、多模态、结构化输出、动态工具发现、MCP、Skills、执行隔离、文件/Shell/网络副作用、远程 Worker、子 Agent、服务 API 和 EX Pilot 集成都未实现，不标为完成。

Runtime 事件有 session/run/step/attempt/sequence，但尚无持久化事件订阅和背压系统。工具是可信 Rust 纯函数；Trait 名称不构成沙箱或权限边界。并行模型调用可显式启用，但工具仍串行执行。当前会话、统计、去重与厂商 replay 均存内存，进程退出后不能恢复。

兼容接口仅支持声明的 Chat Completions 子集，不能声称适配所有第三方服务。Claude/Gemini 的扩展协议、托管工具及厂商平台认证未在本轮开放；详见各适配器文档。

## 真实 API smoke 待验收

| 连接 | 本轮真实请求 | 待验证 |
|---|---|---|
| OpenAI Responses | 未执行 | 实际模型文本流、工具反馈、reasoning replay、usage |
| Claude Messages | 未执行 | 实际版本/模型、签名回放、缓存/输出用量 |
| Chat Completions compatible | 未执行 | 指定服务的具体字段支持、鉴权、结束标志、usage |
| Gemini | 未执行 | 实际模型与端点、函数结果/签名回放、usage |

具备合法凭据并明确发起 smoke 时，配置账号实际可用的模型，要求用 `add` 算 100+200，再用 `multiply` 乘 2。验收应同时看到实际模型流、两次真实本地工具执行、工具结果回传及 600 的最终回答，并检查 response/call 关联和用量。模型若直接心算回答，只能证明文本调用，不足以通过工具闭环。不要把包含私有输入、密钥或有效 opaque 内容的原始日志提交到仓库。

未完成这项检查前，状态保持“代码及离线完成，live 待验收”。下一里程碑为 M16 持久化与恢复。
