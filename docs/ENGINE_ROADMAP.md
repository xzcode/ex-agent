# 通用 Agent 执行引擎与独立客户端路线（M11–M57）

历史基线：M11–M30 工程实现已落地，v1.0.0 对应源码的 OpenAI Responses / `gpt-6-luna` Basic、Coding、Office 独立真实验收全部通过。历史证据见 [M26-M30-ACCEPTANCE.md](M26-M30-ACCEPTANCE.md)，其中记录本机完整工程测试 229 项、真实模型、EX Pilot 跨语言联调和各平台构建结果。M11–M25 验收记录同样作为历史保留。

历史阶段：**M42–M44 输入区配置、环境导航与真实差异记录，1.1.0-rc.3**。RC 交付状态：**已完成并公开发布**。发布源码 `bacd975bf169e89132ce263ba4550d85b84d3c7a`，CI run `50724316023`、attempt 1 的 13 个 job 全部通过；实际发布时间 **2026-12-21 12:09:24（Asia/Kuala_Lumpur）**。71 个公开附件及 tag 指向已核验。范围与结果见 [M42–M44 计划](M42-M44-PLAN.md)及[验收记录](M42-M44-ACCEPTANCE.md)。

历史体验基线：**M39–M41 任务使用体验，1.1.0-rc.2**。RC 交付状态：**已完成**。被测源码为 [`e7f1ee105498ba4d98b4d7fc291a057a0fb8b886`](https://github.com/xzcode/ex-agent/commit/e7f1ee105498ba4d98b4d7fc291a057a0fb8b886)，对应 [CI run 50704714674](https://github.com/xzcode/ex-agent/actions/runs/50704714674)；同提交 verify 已通过 235 项 Rust 测试、32 项前端测试、11 条真实服务浏览器流程及 12 张原始 PNG 核验。原生应用、控制器和公开附件的实际结果见 [M39–M41 验收](M39-M41-ACCEPTANCE.md)。发行结果：已公开发布的开发候选版，[发行与下载](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.2)。

历史客户端基线：M31–M38 的 RC 交付范围随 **1.1.0-rc.1** 于 2026-12-20（Asia/Kuala_Lumpur）完成公开发布；来源为 [`5849e7fd11ce7db007b87413b576a47227338501`](https://github.com/xzcode/ex-agent/commit/5849e7fd11ce7db007b87413b576a47227338501)，见 [CI run 50530176544](https://github.com/xzcode/ex-agent/actions/runs/50530176544)、[M31–M38 验收](M31-M38-ACCEPTANCE.md)与[历史 RC](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.1)。该历史结果不替代后续候选版的同源码验收。当前 [LIVE-ACCEPTANCE.json](LIVE-ACCEPTANCE.json) 仍为 pending，稳定版继续受[发布门禁](RELEASE.md)约束。

## E1：独立引擎与模型协议（M11–M15）

| 里程碑 | 实现范围 | 历史验收 | 状态 |
|---|---|---|---|
| M11 | 根 Cargo workspace、protocol/core 端口、mock、native pure tools、CLI；迁移基础运行行为 | 编译、依赖隔离、10 课独立 workspace、多步计算、错误反馈、上限/取消/去重通过 | 代码及离线完成 |
| M12 | OpenAI Responses、共享 SSE、规范化事件与完整 replay、错误/usage/能力 | fixture 和真实本机 HTTP 工具闭环通过；局部 done 不执行工具、reasoning/phase 保留 | 代码及离线完成；`gpt-6-luna` 真实三类任务通过 |
| M13 | Claude Messages、block 累积、tool_result、thinking/signature、stop_reason | 公共 Runtime 工具闭环通过；签名与原始内容保序，拒绝/截断/断流不执行工具 | 代码及离线完成；live 待验收 |
| M14 | Chat Completions、Base URL、显式兼容选项及模型能力 | 请求/工具/usage fixture、TLS/凭据配置策略、终态与兼容范围通过 | 代码及离线完成；具体服务 live 待验收 |
| M15 | Gemini；多 provider 配置和运行间显式切换 | Gemini 公共 Runtime 闭环、thoughtSignature 回放、跨 scope 拒绝、切换失败原子性通过 | 代码及离线完成；live 待验收 |

## E2：工程运行时、安全与工具系统（M16–M20，代码及离线验收完成）

| 里程碑 | 实现范围 | 验收门槛 |
|---|---|---|
| M16 | Session/Run/Turn/Step/Attempt ID、SQLite 会话/事件/工具记录、恢复 checkpoint | 进程重启恢复历史和用量；工具 intent 与结果可追溯；未知副作用不盲目重跑 |
| M17 | Context 管理、窗口与 Token 估算、裁剪、摘要、缓存友好构造、provider replay 保留策略 | 长会话可继续；工具请求与结果不被拆断；错误/摘要不抹掉重要约束；区分估算与实际用量 |
| M18 | 完善 Runtime 状态、事件订阅、取消、超时、重试、资源预算、并发基础 | 可取消模型请求；区分正常结束/拒绝/截断/停止/失败；预算可配置；不将未知用量算零 |
| M19 | 异步工具接口、Schema 验证、结构化结果、动态 Registry、ActiveToolSet 与按需发现 | 不改 Core 即可注册新工具；不支持的 schema 明示拒绝；未暴露或未授权工具不能执行 |
| M20 | Permission Policy、审批与 workspace/执行环境边界，隔离能力探测 | 默认最小权限；路径、网络与副作用风险分开控制；隔离不可用时明确拒绝受限操作；越权/注入测试 |

本阶段采用真实 SQLite 与子进程 kill/reopen 验证恢复，模型仍使用 fixture；两种证据独立记录。M20 完成 permission policy、审批、workspace/network 边界与实际 namespace 探测，并在缺少执行后端时拒绝所有受限动作。它不代表文件/Shell 沙箱已经实现。详见 [storage](storage.md)、[context](context.md)、[tools-policy](tools-policy.md)。

## E3：可用 Agent 能力（M21–M25，代码及离线验收完成）

| 里程碑 | 实现范围 | 验收门槛 |
|---|---|---|
| M21 | 受限文件读写、目录搜索、代码搜索、局部 patch、Diff | workspace 内完成代码编辑任务；拒绝越界、符号链接逃逸等；写入需授权并记录 |
| M22 | 受限 Shell/进程、PTY、Git、构建与测试 | 在隔离环境完成编译、修复、测试；执行超时/取消有效；权限检查与审计先于执行 |
| M23 | MCP Client（本地 stdio、远程受支持传输）、工具发现和结果转换 | MCP 工具通过同一 Registry 执行；认证及权限隔离，连接异常可处理；不自动信任外部描述 |
| M24 | Agent Profiles、项目指令、Skills 加载与信任边界 | 不改 Runtime 切换角色/工具/策略；文件/技能内容不能绕过授权 |
| M25 | Coding、Office 等至少两个独立 Profile，最小办公产物工具，任务验证机制 | 同一引擎执行真实工作区编程任务及文档/数据产物任务；有可验证结果；不复制 Agent Loop |

本批新增三个实际实现的 crate：`agent-executor-local`、`agent-mcp`、`agent-profiles`。真实 Coding 验收执行 C 编译失败→修复→重编译成功；Office 验收生成 Markdown/CSV 并独立解析验证。模型决定仍由 fixture 提供，文件、进程、MCP transport、审批及恢复均实际执行。支持边界为 Linux 本地后端、MCP 2025-11-25 的明确子集和最小办公格式；不据此声明跨平台或全协议兼容。

## E4：服务化、调度与发布（M26–M30，历史基线已完成）

| 里程碑 | 实现范围 | 验收门槛 |
|---|---|---|
| M26 | Local/Remote Worker、环境与产物抽象、认证与授权 | 同一任务可在两个受支持执行环境运行；环境权限隔离，断线/未知执行状态可追溯 |
| M27 | 子 Agent、任务拆分、受控并行与调度 | 子任务继承或收紧权限和预算；资源冲突有控制；可取消并聚合结果 |
| M28 | Rust SDK、服务 API、会话与运行事件订阅 | 外部应用无需解析 CLI 文本即可创建会话、执行任务、订阅事件及取消 |
| M29 | CLI/TUI 打磨、EX Pilot 接入（通过公开 SDK/API） | 独立 CLI 和 EX Pilot 原生引擎入口均可使用，具体 EX Pilot 集成以其仓库协作为准 |
| M30 | 综合评测、跨平台构建、发布与运维文档 | 关键安全、恢复、编程/办公链路真实验收；明确支持平台和 provider；达到门槛后发布 v1.0 |

M26 新增 `agent-worker`，M27 新增 `agent-scheduler`，M28 抽出共享 `agent-host` 并增加 `agent-sdk` / `agent-service`。M29 的 EX Pilot 变更位于该项目的 `execvori-runtime-exagent` 模块，通过 API v1 接入。M30 支持 Linux x86_64/ARM64、macOS Intel/Apple Silicon、Windows x64 原生控制器构建；实际工作区执行端当前为 Linux。HTTP v1 不暴露任意调度环境创建，调度器通过 Rust SDK 使用。每项实际结果与发布状态在本批验收文档及 CI 中更新。

## M11 第一批实施边界（已执行）

1. 冻结前十课独立目录及现有 CI；根工作区开始独立演进。
2. 创建协议数据类型（ID、ModelRequest、ModelTurn、ModelEvent、ToolCall、ToolResult、Usage、StopReason、ModelError），以及 core 端口。先以最小集合支撑 M10 回归，避免一次性设计所有未来字段。
3. 提取有界 Runtime，保持状态、预算、工具反馈与去重的基本语义；采用 mock provider 验证多步骤依赖与异常。UI 通过事件接收输出。
4. 提取工具注册与纯计算工具；正式实现沿用严格输入验证，不引入文件、Shell 或远程副作用。
5. CLI 装配模块；根 Cargo workspace 进行 fmt/check/test 和一次可运行 demo。清晰区分 mock 与 live。
6. 提交 M11 代码、说明和验收结果；M12 才接入实际 OpenAI adapter，随后逐步迁移流式细节。

M11 的目的不是追求 crate 数量，而是形成可依赖、可测试、可独立演进的接口边界。M10 原有真实 API 模式仍可用于手动对照。未通过真实模型验收前，不宣称多模型产品已可用。

## E5：独立应用与多端体验（M31–M38，RC 交付范围完成）

在同一自研引擎之上实现 EX Agent 自己的桌面、Web、Android 和 iOS 客户端。EX Pilot 的集成、截图与发布包属于该产品，不能作为本阶段 EX Agent 的验收证据。具体设计与范围见 [M31-M38-PLAN.md](M31-M38-PLAN.md)。

| 里程碑 | 实现范围 | 验收门槛 | 状态 |
|---|---|---|---|
| M31 | 独立工作台、品牌、主题、语言与可访问控件 | 本仓库实际页面、键盘与焦点、空态/错误态/运行态及原始截图 | RC 验收完成 |
| M32 | Windows、macOS Intel/Apple Silicon、Linux x86_64 桌面应用 | 对应安装包启动原生 WebView 与捆绑服务，完成认证任务和关闭清理 | 四桌面任务与实际导出通过 |
| M33 | 独立 Web、浏览器会话与模型/环境选择 | 实际服务上的同源认证、任务与确切审批流程 | 真实服务 Web 验收完成 |
| M34 | 独立 Android App | APK 包身份、模拟器安装、原生界面认证任务与原始截图 | debug APK／模拟器验收完成 |
| M35 | 独立 iOS App | 模拟器与设备归档构建、模拟器认证任务；签名与真机分别记录 | Simulator／未签名 archive 验收完成 |
| M36 | 跨端会话、持久事件、提交回执与并发元数据 | 双客户端、重连、重复请求、revision 冲突与未知结果不重放检查 | 同服务多客户端验收完成 |
| M37 | 会话查找、状态筛选、快捷键、审批详情与手机操作 | 完整浏览器回归、桌面/手机/短屏布局与确切操作作用域检查 | 浏览器及原生交互验收完成 |
| M38 | 全平台打包、版本/提交身份、摘要、许可证与发布 | 同一提交的全部强制门禁、完整产物及实际 Release 结果 | 同源码 RC 验收与发布完成 |

客户端实现不改变执行边界：Web、Android 和 iOS 连接同一个已配置的 HTTPS 服务时共享其会话；桌面自有的临时 loopback 服务只服务本机，不自动与其他独立服务合并数据。手机任务由所连宿主或 Worker 执行，macOS／Windows 的受限文件与进程操作仍使用已配置的 Linux Worker，Linux 本地执行仍须满足隔离能力。当前 Android 为 debug APK，iOS 为 Simulator 应用和未签名设备 archive，macOS 包未公证；物理手机、生产签名和商店发行未由本次 RC 完成。确定性任务验证了实际服务链路，不替代当前源码仍为 pending 的真实模型验收。安装与模型／宿主设置见 [快速开始](CLIENT-QUICKSTART.md)，该指南同时包含在控制器压缩包中。


## E6：任务入口、导航与本轮结果（M39–M41）

**1.1.0-rc.2** 复用既有 Runtime、宿主 catalog、持久会话与审批 API，改进共用工作台的三条日常流程。RC 范围状态：**已完成**。本批计划与实际验收分别见 [M39–M41 计划](M39-M41-PLAN.md)和[验收记录](M39-M41-ACCEPTANCE.md)。

| 里程碑 | 实现范围 | 身份及验收约束 |
| --- | --- | --- |
| M39 | 草稿先写、上下文确认、创建并发送；当前会话配置优先、最近成功配置回退；模型入口复制草稿 | 真实路径／Worker ID 通过 catalog 校验；创建确认后仍需身份、选择和草稿一致才提交一次；迟到响应不抢选择、不误发 |
| M40 | 来源内置顶与取消置顶、已加载会话计数、状态入口、本次访问的新动态基线 | 不向权限或会话元数据写入偏好；状态入口先读最新会话再审阅准确动作；浏览器、手机及短屏布局有原始截图 |
| M41 | SessionView.run_id、清除上一轮报告、本轮投影与真实阶段、摘要及折叠诊断；receipt 同步 epoch；连续重启恢复 | 当前报告必须匹配 session/run；旧 GET 不得覆盖新 admission；清理未确认不能宣布本轮完成；unknown 不重放 |

已确认的同提交 verify 包含完整 Rust workspace、前端投影测试及 11 条真实服务浏览器流程。新增实际流程覆盖草稿确认、模型／环境沿用、取消置顶的刷新保持、确切审批导航、两轮结果隔离及迟到旧响应。完整控制器、原生安装和发行门禁使用同一源码，完成结果在验收记录中单列。

任务阶段优先采用服务状态，再结合当前运行事件；统计使用匹配报告，未完整提供的用量保持未知。工具数是已加载调用数；历史事件保留在执行服务，界面按已加载范围展示。来源内偏好不等于跨设备任务状态：固定 HTTPS 来源可在同一浏览器中沿用，桌面动态端口不承诺跨重启保存，新动态基线在刷新后重建。

当前 live 记录、生产签名、公证和商店发行继续单独验证。本批只说明 M39–M41 的 RC 交付范围，不追加新的里程碑或把历史平台／模型证据套用到新源码。

## E7：输入区配置、环境导航与真实差异记录（M42–M44）

**1.1.0-rc.3 已完成 M42–M44 并[公开发布](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.3)**。发布源码 `bacd975bf169e89132ce263ba4550d85b84d3c7a`、[run 50724316023](https://github.com/xzcode/ex-agent/actions/runs/50724316023)、attempt 1。工程与 Web、四桌面、两手机、五控制器及 publisher 的 13 个 job 全部通过；所有证据属于本轮源码，历史成功项没有用于补齐门禁。

| 里程碑 | 实现范围 | 必须保留与验证的约束 |
| --- | --- | --- |
| M42 | 环境在输入框上沿，Profile／模型在底栏；选择浮层、搜索与键盘；首页发送创建后提交；原生空会话入口保留 | 选项来自 host catalog；已有绑定不可热切换；认证／选择 epoch、草稿和 idle＋cleanup 检查后仅提交一次；未知响应只查原身份 |
| M43 | 真实环境分组、同名目录可辨、统一折叠、来源内布局、导航隐藏、专注恢复、可调详情宽度 | workspace 全路径与 Worker ID 分别作为身份；不推测 Git 项目；置顶不重复；计数限已加载范围；不写入权限或服务元数据 |
| M44 | 每次成功工具调用的差异记录、分类、可确认行数与复制；移动 Results 下的 Changes 子页 | 只读取当前 run 工具；file_write／patch 为应用、file_diff 为拟议、git_diff 为快照；失败、unknown、截断与不完整文本保守展示；查看不执行 |

[verify job](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156523507551) 实际通过 **235 Rust／0 失败／0 忽略、50 前端／0 失败和 13 条 browser 流程**。12 张 Web 与 6 张原生图均已目视检查并原字节归档。报告绑定 `bacd975bf169e89132ce263ba4550d85b84d3c7a`、rc.3、dirty=false、real_service=true、browser_sandbox=true、live_provider=not_run。[截图清单](screenshots/m42/manifest.json)保留 18 张图的本次来源、artifact 及摘要；publisher 已核对 71 个公开附件的确切集合、远端字节与源码标签。

历史 `82ea7f9` 两次 Windows 恢复夹具失败；历史 `36d62cd` Windows 恢复 14／14 通过，但 CLI smoke 只返回帮助文本和零工具，其 iOS 中文 OCR 进程在 30 秒超时且未产出判定，认证任务与包校验未运行。失败日志与旧图保持原来源，不能改标为当前矩阵。

checkpoint 前 30 秒、durable commit 后同 owner／epoch 真 renew 1 秒、实际 kill／expiry 等待以及 10 秒 cooldown 前置断言属于 `36d62cd` 的测试夹具修复，生产租约与 fencing／no-replay 不变。当前 `bacd` 修改 controller smoke 和两个 iOS Python 脚本：native Python argv 列表传字面 `/chain`，严格要求唯一真实 600／两工具报告；OCR 使用原有 120 秒可见性总期限的剩余预算，保持四项检查、连续两帧、原始 PNG 及到期失败。本次五控制器严格输出、iOS 脚本回归、两语言可见性、Simulator 任务及包校验均已通过；没有据此推断旧 OCR 超时的根因。

差异按工具调用保留原文和来源；同文件多次返回不合并为净差异，只有完整可解析 unified diff 才显示精确行数。每记录展示最多2000行，复制仅含该次工具实际返回的全文。配置入口不新增 reasoning effort、审批模式、分支／worktree、附件或凭据能力；未知提交、未知副作用与重启身份仍保留原约束。真实模型、生产签名、公证、物理设备和商店发行独立记录。

当前 bacd 五控制器均已完成严格链检查与同源打包：Windows portable 71／0、其余各 73／0，全部恢复 14／14；Linux ARM 另有 26 项执行测试。实际 native argv 保留字面 `/chain`，唯一报告为 completed／final_answer／600、三次响应和两次成功工具。公开包也已通过 publisher 的远端字节核验；重复平台计数不与 verify 的 235 项相加。

四桌面与两款手机应用均通过本次实际任务、包身份及原图审阅。四桌面都独立验证了 179 字节 Markdown 导出；两手机均核对 HTTPS、可见 600、receipt、cursor=32、cleanup=true 和服务 exit 0。iOS 中英各两连续帧的四项检查均为 true，12 项脚本回归、7 项策略测试及 1 项真实 UI 测试通过，包内 Simulator 程序与实测安装哈希一致。Intel DMG 在同一 job 内首次因 Resource busy 失败，第二次使用独立输出路径成功；DMG 安装和代码封印通过，macOS Gatekeeper 仍为 rejected_unsigned_preview。生产签名、公证、物理设备和商店发行未由本次 RC 完成。 手机原生端到端范围是 HTTPS 登录、创建、发送、结果、回执和清理；确切审批与丢失响应由 Web 流程验证，持久重启恢复由 Runtime 测试验证。
## E8：长对话阅读、工具原文与快捷操作（M45–M47）

**[1.1.0-rc.4](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.4) 已完成本批 RC 范围并公开发布**。发布源码 `2705257443b36020df41c4625f28ab5ceaeb837d`；[run 51565562404](https://github.com/xzcode/ex-agent/actions/runs/51565562404)、attempt 1 / 2 / 3 / 5 的 13 项必需门禁全部通过。235 项 Rust、59 项前端及 16 条真实服务浏览器流程通过；12 张 Web 和 6 张原生图逐张审阅并按原字节归档，71 个公开附件完成远端字节和标签身份核对。

| 里程碑 | 交付行为 | 验收重点 |
| --- | --- | --- |
| M45 | 稳定消息和工具节点、页面内阅读锚点、返回最新、对话内查找及前后导航 | 真实流式更新不打断回看、选区或长输出滚动；分页历史 A→B→A 恢复；查找限已加载记录并按记录计数 |
| M46 | 参数／输出分别复制及只读全文、用户提示追加草稿、空输入框 ↑ 恢复提示 | 原文对应实际字段，空值不丢失；不补全截断内容；已有草稿、输入法和超长输入受保护；不自动发送 |
| M47 | 输入区加号菜单、Ctrl／⌘+K 操作与会话搜索、可用性和键盘导航 | 动作受当前会话和认证作用域约束；保留 slash 提示原意；导航、查找和查看不产生工具执行或任务提交 |

真实预验收定位了 100 像素跟随阈值将距底部 65 像素的回看误判为跟随的问题。修复后同源码浏览器流程中的恢复误差约 0.14 像素，原 3 像素门槛未放宽；旧分页测试的异步按钮定位竞态改为一次 DOM 读取，后续业务断言保留。全部平台证据取自当前源码，详见[M45–M47 计划](M45-M47-PLAN.md)、[验收](M45-M47-ACCEPTANCE.md)和[原图清单](screenshots/m45/manifest.json)。

阅读锚点仅本次页面内存；12000 为事件窗口而非消息数量，查找不扩展到未加载历史。工具原文是实际记录值，结构化值格式化显示。手机新控件在窄／短浏览器视口验证，不能等同原生软键盘或物理设备验收。mock／协议 fixture 不替代 pending 的真实模型验收；开发签名 Android、未签名 iOS 归档与未公证 macOS 继续保留既有分发边界。


## M48–M57：日常工作台深化与候选版汇总

M48–M50 随 [rc.5](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.5) 发布。M51–M56 实现执行活动、差异审查、并行任务中心、推理档位与上下文、只读能力清单和跨端导航，M56 分支完整工程及原生 CI 已通过。M57 收尾并汇总为 rc.6，当前发布状态以实际同源码完整矩阵和 Release 为准；不将分支 CI 当作最终发行证据。MCP 编辑/实际连接、动态授权、实时第三方模型及生产签名仍有独立边界。见 [M57 计划](M57-PLAN.md)。
