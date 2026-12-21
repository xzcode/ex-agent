# EX Agent

[English](README.md) | [简体中文](README.zh-CN.md)

具有独立桌面、Web、Android 和 iOS 客户端的 Agent 应用，底层使用自主实现的 Rust 执行引擎。

**[1.1.0-rc.3：M42–M44 已公开发布](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.3)。** 本版把模型／Profile／环境选择放到草稿附近，按真实执行环境组织会话，并展示本轮工具返回的差异记录。发布源码：`bacd975bf169e89132ce263ba4550d85b84d3c7a`；[CI run 50724316023](https://github.com/xzcode/ex-agent/actions/runs/50724316023)，attempt 1；实际发布时间：**2026-12-21 12:09:24（Asia/Kuala_Lumpur）**。13 个 job 全部通过，71 个公开附件已核验。参见[下载入口](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.3)、[M42–M44 计划](docs/M42-M44-PLAN.md)及[验收记录](docs/M42-M44-ACCEPTANCE.md)。

桌面应用捆绑 EX Agent 的本机独立服务和界面；Web 与手机连接同一已配置服务时共享会话，无需安装 EX Pilot。参见[客户端指南](docs/CLIENTS.md)、[原生构建指南](docs/clients-native.md)、[M42–M44 计划](docs/M42-M44-PLAN.md)及[发布说明](docs/RELEASE-NOTES.md)。

首次使用请先看[下载、安装与模型／宿主配置](docs/CLIENT-QUICKSTART.md)。控制器压缩包包含该指南；原生安装器用户可查阅在线指南。

## 独立客户端

| 客户端 | 交付形式 | 任务执行位置 |
|---|---|---|
| Windows x64 | 桌面安装器 | 捆绑服务；工作区操作使用已配置的 Linux Worker |
| macOS Intel / Apple Silicon | 分架构 DMG | 捆绑服务；工作区操作使用已配置的 Linux Worker |
| Linux x86_64 | 桌面 DEB | 捆绑服务；本地执行须通过内核隔离能力检查 |
| Web | 服务内的 Web 界面及独立 Web ZIP | 已连接的 EX Agent 服务 |
| Android | 独立应用及 debug APK | 通过 HTTPS 连接 EX Agent 服务 |
| iOS | 独立应用、Simulator 应用及未签名设备归档 | 通过 HTTPS 连接服务；真机安装需要 Apple 签名 |

工作台提供任务对话、工具活动、确切动作审批、会话搜索、命名与归档、明暗主题、中英文、键盘操作及手机布局。连接同一服务的设备共享持久会话和事件。桌面实例拥有自己的本机 loopback 服务和私有状态，其动态地址不是手机宿主地址，不同独立服务不会自动合并会话。

桌面首次启动使用明确标注的离线模型，发送 `/chain` 可实际运行工具反馈链并得到 600。真实模型由宿主配置，凭据放在项目之外；界面选择服务允许的连接，不在浏览器保存模型 API Key。

**发布源码的完整矩阵已通过。** [verify job](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156523507551) 通过 235 项 Rust、50 项前端测试和全部 13 条真实服务浏览器流程。四桌面、Android、iOS 和五控制器分别完成实际任务及包身份检查。五控制器均由严格字面 `/chain` 得到 600、三次模型响应和两次成功工具，每个平台的恢复 suite 均为 14／14。publisher 已核对标签指向、71 个公开附件的确切集合及远端字节。[M42–M44 验收](docs/M42-M44-ACCEPTANCE.md) 分别记录各 job、artifact、摘要和历史候选结果。

历史诊断保留在验收记录：`82ea7f9` 的两次 Windows 恢复夹具均在 durable checkpoint 前失败；`36d62cd` 的 Windows 恢复 14／14 通过，但 CLI smoke 为帮助文本与零工具，其 iOS 中文 OCR 超时且未返回判定，该源码的认证任务与包校验未运行。发布源码已通过补强后的控制器检查和完整 iOS 验收。OCR 保留既有 120 秒可见性期限、四项判定及连续两帧要求；本次通过不说明已查明此前超时的根因。

Linux x64、Windows x64、macOS Intel 与 Apple Silicon、Android、iOS 的原生任务及包身份均已通过，原始任务图已逐张核对。四个桌面都实际保存并独立验证了 179 字节 Markdown 导出。两款手机应用均完成 HTTPS 任务、可见 600、回执、事件游标 32、确认清理及服务 exit 0；iOS 包中 Simulator 程序与 UI 测试实际安装程序的哈希一致。Intel DMG 在同一 job 内创建两次：首次返回 `Resource busy`，第二次使用独立输出路径成功。生产签名、公证、物理设备和商店发行继续单列。 手机原生端到端范围是 HTTPS 登录、创建、发送、结果、回执和清理；确切审批与丢失响应由 Web 流程验证，持久重启恢复由 Runtime 测试验证。

[当前真实模型验收](docs/LIVE-ACCEPTANCE.json)仍为 **pending**。确定性浏览器／原生任务实际运行引擎和工具，模型响应来自内置 mock 或本机协议 fixture。Android 交付使用 debug 签名 APK；iOS 提供 Simulator 应用和未签名设备归档，不提供已签名 IPA 或 TestFlight；macOS 包尚未公证。模拟器验收、物理设备验证、生产签名与商店发行分别记录。详见[发布门禁与平台范围](docs/RELEASE.md)。

## 开始、查找和查看任务

M42–M44 复用既有宿主配置与执行边界，改进三条日常流程。

1. **在草稿旁核对任务配置。** 首页输入框上沿选择环境，底栏左侧选择 Profile，右侧选择模型。模型和环境可搜索，选项对应宿主允许的真实连接与执行位置。发送后先确认会话创建，再在认证、选择和草稿仍匹配时提交一次。顶部“新建会话”保留先创建空会话的独立流程；已有会话的配置入口会新建另一会话并保留未发送草稿，原有模型／Profile／环境绑定保持固定。
2. **按真实环境找到会话。** 分组使用工作区完整路径、Worker ID 或通用环境；同名目录保持独立，并显示足以区分的父路径。置顶会话只显示一份，搜索、筛选与计数针对已加载列表。可以折叠分组或桌面导航、临时进入专注模式，并用拖动或键盘调整详情面板宽度。这些显示操作不改变执行中的任务或权限。
3. **查看本轮结果与差异记录。** 结果使用服务提供的当前运行身份。变更按成功工具调用逐条保留：`file_write`／`file_patch` 为已应用，`file_diff` 为拟议比较，`git_diff` 为可能包含其他来源修改的快照。多条记录不累计为仓库净差异。查看或复制不执行工具；每条最多显示前 2000 行，复制取得该次工具实际返回的全文。截断或不完整差异不显示精确行数。

首页草稿及其配置保存在本浏览器标签页的 session storage；置顶、分组折叠、布局和最近成功配置属于当前浏览器来源，不跨设备同步。桌面实例使用动态本机地址，因此这些来源内偏好可能在重启后重置。新动态提示适用于本次页面访问。历史加载、任务状态和恢复操作见[客户端指南](docs/CLIENTS.md)。

如果发送后的网络确认丢失，界面会保留原请求并查询回执，不会自动重复发送。Profile 表示宿主提供的任务配置，不是审批模式开关；本批不增加 reasoning effort、分支／worktree、附件上传或模型凭据编辑入口。

## 实际界面

本次画廊包含发布源码 `bacd975bf169e89132ce263ba4550d85b84d3c7a`／run `50724316023` 的 **18 张原图：12 张 Web 界面和 6 张原生应用**。全部已逐张目视检查并按原字节归档，保留原始尺寸与系统界面。真实服务和工具使用确定性模型 fixture，`live_provider=not_run`。[截图清单](docs/screenshots/m42/manifest.json)与 [Web 报告](docs/screenshots/m42/web-report.json)记录来源和摘要，artifact 身份见 [M42–M44 验收](docs/M42-M44-ACCEPTANCE.md)。

![EX Agent 草稿旁的模型选择](docs/screenshots/m42/ex-agent-desktop-inline-picker-en-light.png)

![EX Agent 本轮差异记录](docs/screenshots/m42/ex-agent-desktop-changes-en-light.png)

![EX Agent 桌面工作台，中文深色主题](docs/screenshots/m42/ex-agent-desktop-conversation-zh-dark.png)

[手机对话](docs/screenshots/m42/ex-agent-mobile-conversation-zh-light.png) · [手机确切动作审批](docs/screenshots/m42/ex-agent-mobile-approval-zh-light.png) · [短屏输入区](docs/screenshots/m42/ex-agent-mobile-short-composer-en-dark.png)

原生任务原图：[Linux x64](docs/screenshots/m42/ex-agent-linux-x64-native-workspace.png) · [Windows x64](docs/screenshots/m42/ex-agent-windows-x64-native-workspace.png) · [macOS Intel](docs/screenshots/m42/ex-agent-macos-intel-native-workspace.png) · [macOS Apple Silicon](docs/screenshots/m42/ex-agent-macos-arm64-native-workspace.png) · [Android](docs/screenshots/m42/ex-agent-android-native-task.png) · [iOS](docs/screenshots/m42/ex-agent-ios-native-task.png)。模拟器原图不表示物理设备或生产签名验收通过。

## 共用引擎与历史记录

[1.1.0-rc.2](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.2) 已完成 M39–M41，来源为 `e7f1ee105498ba4d98b4d7fc291a057a0fb8b886` 和 [CI run 50704714674](https://github.com/xzcode/ex-agent/actions/runs/50704714674)，[原验收记录](docs/M39-M41-ACCEPTANCE.md)保留为历史。M31–M38 随 [1.1.0-rc.1](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.1) 完成交付，其[验收记录](docs/M31-M38-ACCEPTANCE.md)同样保留。两版历史结果均不替代当前 M42–M44 源码的验收。

M11–M30 在包含 20 个 crate 的 Rust 工作区实现。本地与远程 Worker、受限子 Agent 调度、Rust SDK、认证 HTTP API，以及 EX Pilot 的可选公共 API 接入共用同一 Runtime。原 M01–M10 教学项目保持独立。

历史 **1.0.0** 的 OpenAI Responses / `gpt-6-luna` Basic、Coding、Office 验收记录在原样保留的 [M30 报告](docs/M30-LIVE-ACCEPTANCE.json)，包含 14 次模型请求及独立产物检查。这份证据绑定原被测源码，不能作为 rc.3 的真实模型验收；其他 provider 和模型的验证状态分别记录。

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

- [引擎使用指南](docs/ENGINE_GUIDE.md)、[架构](docs/ARCHITECTURE.md)、[M11–M44 引擎与客户端路线](docs/ENGINE_ROADMAP.md)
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
