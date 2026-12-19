# CLI 交互体验改进：验证与交接

日期：2026-12-19（Asia/Shanghai）。本记录仅对应现有 EX Agent 命令行的展示与输入体验，不增加里程碑，不替换 M30 真实模型、平台构建或稳定发布证据。

## 实现范围

本批基于 `01241281590b7894b333abd86a624cc0b3434297` 工作区实现。

- 输入和输出均为 TTY、没有 `--prompt` 或 `--events` 时，显示会话概览、分组帮助、状态、用量和运行摘要。
- `/connections` 标记当前连接；mock 明确显示为离线模拟；不把未报告用量显示成已知零用量。
- `/pending`、工具、Profile 与历史数据改用缩进 JSON，仍序列化完整原对象，不省略审批参数、范围或指纹。
- 交互模式的未知 slash 命令及缺失参数就地提示，不请求模型。`/say TEXT` 显式提交字面正文，包括以斜杠开头的路径或文本。
- 当前 provider 为 mock 时保留全部既有演示命令；非 mock 连接不会将 `/chain` 等演示命令误送入实际模型。
- 管道、重定向、`--prompt` 和 `--events` 保持原输入语义、输出前缀及单行 JSON。退出码、审批身份、运行及恢复语义不变。

展示代码位于 `crates/agent-cli/src/presentation.rs`，CLI 负责选择展示模式。没有新增终端依赖或全屏 TUI；Core、Host、provider、权限、SDK、HTTP/Worker 协议和冻结课程未修改。

EX Pilot 的 GUI 使用 API，位于其独立仓库；此处的变更不会给它增加未实现的能力，也不要求图形端解析 CLI 文本。

## 本次验证

运行环境：Linux x86_64，Rust `1.100.1`、Cargo `1.100.1`。工具链经官方 HTTPS 安装，未关闭 TLS 验证。模型请求只使用确定性 mock 或绑定 `127.0.0.1` 的本地 HTTP 夹具；没有使用实际 provider 凭据或付费模型。

| 命令 | 实际结果 |
|---|---|
| `cargo fmt --all -- --check` | 通过 |
| `cargo test --locked -p agent-cli` | 20 项通过：2 项显示测试、10 项 CLI 测试、6 项持久化测试、2 项 Profile/审批测试 |
| `cargo clippy --locked -p agent-cli --all-targets -- -D warnings` | 通过 |
| `cargo build --locked -p agent-cli` | 通过 |
| `python3 scripts/check_cli_ux.py` | 两组实际 PTY/脚本验证通过，详见下表 |
| `git diff --check` | 通过 |

| 场景 | 验证内容 |
|---|---|
| 真实终端 | 启动概览、分组帮助、当前连接、状态和运行摘要实际通过 PTY 读取 |
| 本地输入处理 | `/sttaus`、错误参数、缺失批准指纹不产生模型请求；`/say` 可将 `/status` 作为实际正文保存到对话 |
| mock 保留 | `/chain` 实际执行两次纯工具并得到 600；截断场景保持退出码 2 |
| 机器输出 | TTY 中使用 `--events` 仍有连续事件序号与最终 JSON 报告；管道和 `--prompt` 继续按旧语义发送 slash 正文 |
| 非 mock 连接误输入 | 连接到本地 HTTP 夹具后，拼错命令及 `/chain` 均被本地处理；夹具观察到零请求 |
| 完整审批 | 从实际 PTY 解析完整待批 JSON，与 `/pending` 再次读取的对象一致；64 位 action fingerprint 保持一致 |
| 拒绝错误审批 | 错误指纹不写文件，也不产生第二次模型请求 |
| 实际执行闭环 | 正确指纹获批后，在独立临时工作区实际创建文件，读取并核对完整内容；第二次回环请求携带工具结果 |

本次针对 CLI 展示与输入分支验证，没有重复全部引擎测试、五平台打包或真实 provider 验收。PTY 和实际文件执行的本轮证据为 Linux；这不构成 macOS/Windows 原生终端或打包验收。

## 被验证源码标识

基准提交加本批工作区修改；交接时尚未推送。以下 SHA-256 标识最终 CLI 源码及终端验收脚本，后续提交本记录时可直接关联对应 commit。

| 文件 | SHA-256 |
|---|---|
| `crates/agent-cli/src/main.rs` | `338adf5336a21aa104690aae207f86a7099c044a7c4b65ec5a4d64ed94f6e596` |
| `crates/agent-cli/src/presentation.rs` | `858f30f01443b6e70404d183618f63daa19e3919abc13f54e83421eb8930014c` |
| `scripts/check_cli_ux.py` | `a061ba20c79fb538fee0c55805723bd00cf5570859282466d71b942d0d0be38d` |

## 后续交接

1. 当前变更独立于已发布 v1.0.0；尚未重新打包或发布。需要发布时，按仓库既有发布门禁选择确切提交并构建产物。
2. 人类展示依赖 stdin/stdout 都为终端。自动化采集应使用管道或 `--events`，不要解析人类排版。
3. `/say` 与本地 slash 校验只作用于人类交互模式；脚本输入有意保留原语义，避免改变调用方正文。
4. 逐行输入方式保持不变；此次没有增加历史编辑、命令补全或多行编辑器。
5. 英文 README 已更新，新增中文 README。历史 M30 文档、真实验收报告和版本号没有修改。
