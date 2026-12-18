# M21–M25 实现与工程验收

本批版本：**0.25.0**。15 个 Rust crate，保持原始 HTTP/SSE、自研 Runtime、原生 MCP 适配，不使用模型 SDK、MCP SDK 或外部 Agent 框架。M01–M10 课程源码和教学 workflow 保持冻结。

## 实际交付

| 里程碑 | 本批代码 | 已验证行为 |
|---|---|---|
| M21 | `agent-executor-local::Workspace` 和 file_read/list/search/write/patch/diff | 真实文件读取、搜索、原子创建和带 SHA 前提的替换；局部补丁与 diff；路径/符号链接/硬链接/特殊文件等边界拒绝 |
| M22 | `LocalExecutor`、隔离 helper、shell_run、git_status/diff、PTY | 真实 namespace/chroot/seccomp、只读运行时、工作区编译修复测试、输出上限、超时、取消、后代清理与宿主 SIGKILL |
| M23 | `agent-mcp` stdio / POST Streamable HTTP | 初始化、版本协商、分页发现、Registry、exact 审批、工具反馈、结构化错误、超时/断线 Unknown、无隐式重放 |
| M24 | `agent-profiles` ProfileConfig/Plan、AGENTS/Skill manifest | Coding/Office 使用同一 Runtime；明确激活、有界引用、hash、无权限提升；会话恢复保留原引用 |
| M25 | Markdown/CSV 写入与独立 TaskContract verifier、CLI 集成 | 真实 Coding 与 Office 任务；文件内容/hash/CSV 聚合和本 run 的真实命令证据验收；Completed 与 verified 分开 |

## 验收层次与结果

全工作区验证包括架构边界、rustfmt、locked compile、严格 Clippy 和 **208 个测试**。最终总数以同批 CI 和完整 `cargo test --workspace --locked` 输出为准。测试中的模型决定来自 mock 或本机 HTTP/SSE fixture；工具、SQLite、进程和 MCP transport 都实际执行，没有真实厂商 API 调用。

### 1. 同一 Runtime 的 Coding 任务

1. 在工作区写入一份故意算错的 C 程序。
2. 通过 exact-approved `shell_run` 在真实隔离进程中编译并运行；测试实际退出 1，保留错误过程结果。
3. `file_read` 读取源码和实际 SHA-256。
4. 写入动作在审批前暂停；获得针对本 action 的授权后，按预期 SHA 修复源码。
5. 同一个精确编译/测试命令再次运行，实际退出 0。
6. 独立验收器核对真实文件 SHA 与当前 run 的已授权、已完成执行 journal。

使用宿主解析后的系统 C 编译器路径，不依赖 `/etc/alternatives` 在沙箱内可见。旧 run 的成功命令证据和后来被改回错误代码的文件均不能通过当前合同。

### 2. 同一 Runtime 的 Office 任务

通过逐项批准的 `office_write_report` 与 `office_write_csv` 写出真实 `.md`、`.csv` 文件；验收器重新读取它们，检查 Markdown 标题与指定文本、CSV 有序表头/行数/整数列总和。修改文件后，验证转为失败。CSV 正确引用逗号、换行和引号，并处理公式样式文本；数值 JSON 仍按数值输出。

### 3. CLI 跨进程审批与恢复

真实 CLI 子进程连接 loopback Chat Completions SSE fixture：

- 模型返回 file_write 后，在任何写入之前暂停并保存 SQLite。
- 错误 fingerprint 在另一个进程中被拒绝，文件未创建，也没有新模型请求。
- 正确 fingerprint 恢复同一 run，实际写入一次，再由下一次模型请求完成。
- 暂停后修改 AGENTS.md 与已激活 SKILL.md，恢复请求仍包含原来冻结的内容。
- 预先从工作区外加载的 TaskContract 验收通过；后来篡改产物，再次验证返回 `passed=false`、CLI exit 3，而原 RunReport 仍为 Completed。
- workspace 内的配置/数据库/合同、路径穿越及指向 workspace 的符号链接别名被拒绝，拒绝数据库路径时不先创建 DB。

### 4. 执行与 MCP 故障路径

本地执行测试实际验证 workspace 外的文件不可见/不可写，宿主环境及私有目录不继承，网络和额外 namespace/mount/调试能力受限；覆盖真正 PTY、超时、取消、后台进程、宿主被 SIGKILL 后进程树终止。不可启动完整隔离时不退回宿主执行。

MCP 使用真实 loopback HTTP/分片 SSE 与隔离 Python stdio 服务。测试初始化、分页、ping、关联 ID、严格 JSON、schema、metadata/凭据变更、审批前零调用、isError 结构化输出，以及断线、404、超时、非法输出、future drop 和关闭清理。不自动重新初始化或重发工具请求。

## 操作系统、协议与格式边界

- **本地后端：Linux。** 文件需要 openat2；进程需要可用 user/mount/network/IPC/PID namespaces、chroot、seccomp 和固定的 unshare。macOS/Windows 后端与安装包不属于本批交付。只读工具链目录由宿主明确配置；隔离环境没有一般外网访问。
- **MCP：固定 2025-11-25 子集。** 支持 stdio 和 POST Streamable HTTP，接受 JSON/SSE 响应。没有 OAuth 浏览器流程、旧 SSE transport、HTTP GET 后台订阅、自动断线重放、sampling/elicitation/tasks 等完整扩展。Schema 沿用明确的离线支持子集。
- **Office：真实 Markdown 与 CSV。** 本批没有 DOCX/XLSX/PPTX 引擎，也不把文件扩展名伪装成这些格式。
- **验收：宿主明确声明的可计算条件。** 文件、CSV 与当前 run 的执行证据能被核验；文稿事实、审美、任意业务语义和真实模型任务成功率没有因此自动获得保证。
- **恢复：未知副作用保持暂停。** timeout/断线不等于回滚；未确定的结果不得盲目重跑。本批没有通用外部 reconciliation 接口。
- **并行：工具仍顺序执行。** M26 Worker、M27 子 Agent/调度、M28 SDK/API、M29 EX Pilot、M30 综合发布继续保留为后续阶段。

## 复现

```sh
python3 scripts/check_architecture.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked -p agent-cli -- --workspace /absolute/project --check-environment
```

`--check-environment` 是诊断命令，启动失败会报告 `available=false`，其命令退出码不单独代表隔离验收通过。集成测试要求完整后端实际可运行，失败即测试失败，不自动跳过或换成无隔离命令。

本机完整仓库包含 Cargo 创建的硬链接构建产物，直接对该树探测按既定规则返回 `available=false`；使用干净临时工作区实际探测返回 `available=true`。这属于当前 workspace 内容限制，详见本地执行文档，不能把诊断命令退出 0 当作启动成功。

GitHub Actions 固定 Ubuntu 24.04，并仅在一次性 runner 上显式启用受限制的 unprivileged user namespace 测试条件；测试以普通 runner 用户运行，未使用 sudo cargo。此配置不会修改产品用户的系统策略。程序本身只探测并拒绝不支持的环境。

详细模块说明：[本地执行](local-execution.md)、[MCP](mcp.md)、[Profiles / Skills / 产物验收](profiles.md)、[CLI 指南](ENGINE_GUIDE.md)、[存储](storage.md)。
