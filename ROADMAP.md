# EX Agent 开发路线

## 第一阶段：Agent 基础学习（M01–M10）

采用 Rust；不使用模型 SDK 或现成 Agent 框架。第一阶段每课只增加当前需要的知识，保留独立可运行的 Cargo 项目。

| 课程 | 内容 | 目标 | 学习状态 |
|---|---|---|---|
| M01 | HTTP 模型请求 | 理解请求、响应、JSON | 学员已确认 |
| M02 | CLI 聊天 | 输入输出与交互循环 | 学员已确认 |
| M03 | 多轮对话 | Message、History、Context | 学员已确认 |
| M04 | 系统提示词 | System Prompt 与指令 | 学员已确认 |
| M05 | 流式响应 | SSE、异步处理、Token 统计 | 学员已确认 |
| M06 | 第一个工具 | Function Calling、JSON Schema | 学员已确认 |
| M07 | 工具注册 | Tool Registry 与参数校验 | 学员已确认 |
| M08 | 工具执行与反馈 | Call ID、Tool Result | 学员已确认 |
| M09 | Agent Loop | 自主循环与停止条件 | 学员已确认 |
| M10 | 基础 Runtime | 状态、异常、重试与预算 | 代码及离线验证通过，进入架构规划 |

每课：问题 → 原理 → 协议 → 最小实现 → 代码讲解 → 实际运行 → 实验 → 局限 → Git 保存 → 学员确认。
M01 GitHub Actions 离线验证通过，学员已确认学习验收；真实 API 调用结果未获得独立验证。
M02 GitHub Actions 离线验证通过，学员已确认学习验收。
M03 GitHub Actions 离线验证通过，学员已确认学习验收。
M04 GitHub Actions 离线验证通过，学员已确认学习验收。
M05 GitHub Actions 离线验证通过，学员已确认学习验收。
M06 GitHub Actions 离线验证通过，学员已确认学习验收。
M07 GitHub Actions 离线验证通过，学员已确认学习验收。
M08 GitHub Actions 离线验证通过，学员已确认学习验收。
M09 GitHub Actions 离线验证通过，学员已确认学习验收。
M10 提取 AgentRuntime，增加生命周期事件、有限重试、请求及已报告 Token 预算、统计与进程内调用去重。GitHub Actions 34 项测试及离线演示通过（769fd65）；用户确认继续进入架构规划，真实 API 未独立验证。
完成前十课后进入通用 Agent 执行引擎架构调整。历史课程冻结，不在 lessons/ 内进行产品重构。


## 第二阶段：通用 Agent 执行引擎（M11–M30）

架构方案：[ARCHITECTURE.md](docs/ARCHITECTURE.md)；详细阶段及验收：[ENGINE_ROADMAP.md](docs/ENGINE_ROADMAP.md)。

历史基线：M11–M30 工程实现已落地。统一 Runtime、原始模型 HTTP/SSE、SQLite 恢复、权限与实际执行器继续复用；新增本地/远程 Worker、受控子 Agent 调度、Rust SDK、HTTP API、EX Pilot 适配和五平台打包发布流水线。工程验收、跨平台 CI 与真实模型验收分别记录，稳定版必须通过发布门禁。见 [M26–M30 验收](docs/M26-M30-ACCEPTANCE.md)。

| 阶段 | 范围 | 目标 |
|---|---|---|
| E1 | M11–M15 | 独立 Rust Workspace、统一模型协议、OpenAI/Claude/兼容 API/Gemini |
| E2 | M16–M20 | 持久化、上下文、执行控制、工具发现、权限与隔离 |
| E3 | M21–M25 | 文件、Shell、Git、MCP、Skills 与 Agent Profiles |
| E4 | M26–M30 | Worker、子 Agent、SDK/API、EX Pilot 接入、评测与发布 |

M26–M30 交付说明：[API/SDK](docs/api.md)、[Worker](docs/workers.md)、[多 Agent 调度](docs/scheduler.md)、[发布与支持矩阵](docs/RELEASE.md)。M11–M15、M16–M20、M21–M25 验收另作历史记录。前十课源码和原有教学 workflow 保持不变。

M30 已完成：OpenAI Responses / `gpt-6-luna` 的 Basic、Coding、Office 独立真实验收全部通过；[v1.0.0](https://github.com/xzcode/ex-agent/releases/tag/v1.0.0) 已完成同提交五平台 CI、全部附件内容核验和正式发布。其他 provider/model 的真实兼容性单独记录。后续优化以用户实际任务、平台支持和当前文档明确的缺口为依据，不将编译成功或模型结束当作所有功能验收完成。

## 第三阶段：独立应用与多端体验（M31–M38）

EX Agent 在自己的仓库维护产品界面与原生客户端。EX Pilot 作为可选的公共 API 使用者，不替代本阶段产品交付。**1.1.0-rc.1** 已于 2026-12-20（Asia/Kuala_Lumpur）公开发布，M31–M38 的 RC 交付范围已完成；同源码验收见 [验收记录](docs/M31-M38-ACCEPTANCE.md)。阶段范围和逐项门槛见 [M31–M38 计划](docs/M31-M38-PLAN.md)。

| 里程碑 | 范围 | 验收入口 | 状态 |
|---|---|---|---|
| M31 | EX Agent 工作台、主题、语言与品牌 | Web 状态测试及原始界面截图 | RC 验收完成 |
| M32 | Windows、macOS 两架构、Linux 桌面包 | 从安装包启动原生 WebView 与服务，完成任务和清理 | RC 验收完成 |
| M33 | 独立 Web、浏览器认证与部署 | 实际 HTTP 服务和浏览器流程 | RC 验收完成 |
| M34 | 独立 Android App | APK 身份、安装、原生 UI 认证任务 | RC 验收完成 |
| M35 | 独立 iOS App | Simulator 认证任务、设备归档；签名另列 | RC 验收完成 |
| M36 | 持久会话、多设备读取、回执及并发元数据 | 双浏览器、分页、revision 和未知回执回归 | RC 验收完成 |
| M37 | 搜索、快捷键、审批审阅、手机操作、无障碍标签 | 键盘、短屏、手机及完整工具参数检查 | RC 验收完成 |
| M38 | 同源多平台产物、摘要、许可证与发布 | 全部强制工程及原生门禁通过后创建 Release | RC 验收完成 |

构建成功、确定性任务通过、真实模型通过和签名／商店发行是不同结果，分别记录；最终发行状态以确切提交的 CI 与 Release 为准。当前 [LIVE-ACCEPTANCE.json](docs/LIVE-ACCEPTANCE.json) 为 `pending`，M30 的历史真实模型报告不能用于放行当前稳定版。


## 第四阶段：任务使用体验（M39–M41）

版本 **1.1.0-rc.2**，本批仅覆盖 M39–M41。RC 交付状态：**已完成**。被测源码为 [`e7f1ee105498ba4d98b4d7fc291a057a0fb8b886`](https://github.com/xzcode/ex-agent/commit/e7f1ee105498ba4d98b4d7fc291a057a0fb8b886)，对应 [CI run 50704714674](https://github.com/xzcode/ex-agent/actions/runs/50704714674)；发行结果：已公开发布的开发候选版，见[发行与下载](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.2)。

本批参考公开产品操作说明，使用已有模型、环境、会话、审批和持久事件能力，完成以下三条日常操作流程。实现与同提交 verify 已通过，原生应用、控制器和公开附件结果以 [M39–M41 验收记录](docs/M39-M41-ACCEPTANCE.md)为准。

| 里程碑 | 已实现行为 | 已确认的同提交证据 |
| --- | --- | --- |
| M39 | 首页先写草稿，确认模型／类型／环境后创建并发送；当前会话配置优先；模型入口复制草稿到新会话 | 真实服务只创建一次、只提交一次；取消和迟到创建响应不误发；实际工作区路径／Worker ID 沿用，旧会话绑定保留 |
| M40 | 会话置顶／取消置顶、搜索条件下已加载范围计数、状态快捷入口及本次访问的新动态线索 | 手机置顶与取消置顶刷新后保持、其他浏览器不共享；结果直达、确切审批、历史导航和过期作用域检查 |
| M41 | 明确当前 run_id，按本轮报告与事件显示阶段、工具和结果；receipt 后作废旧同步；admission gap 连续重启保持 unknown | Rust 身份／恢复回归、32 项前端单测、连续两轮与迟到旧 GET 的真实浏览器验收；本轮结果隔离且两轮对话仍可查看 |

该 verify 通过 235 项 Rust 测试、32 项前端测试、11 条真实服务浏览器流程和 12 张原始 PNG 核验。工作树预检作为开发过程另行保留，不替代确切提交的 CI 证据；历史 M31–M38 结果也不替代 rc.2 验收。

置顶和最近成功的配置属于当前浏览器来源；桌面动态 loopback 不承诺跨重启保留。新动态基线不跨刷新或设备保存。阶段采用服务状态与本轮事件，工具计数仅为已加载调用；历史记录保留在服务端，界面按加载范围展示。未知提交读取原回执，不自动重放。具体边界见 [M39–M41 计划](docs/M39-M41-PLAN.md)及[客户端指南](docs/CLIENTS.md)。

本批为 RC 范围的体验交付。当前真实模型验收仍为 pending；生产签名、公证、真机／TestFlight 和商店发行分别记录，不由本批 RC 状态推断完成。

## 第五阶段：输入区配置、环境导航与差异记录（M42–M44）

版本 **1.1.0-rc.3**。M42–M44 的 RC 交付状态：**已完成并公开发布**。发布源码 `bacd975bf169e89132ce263ba4550d85b84d3c7a`，[run 50724316023](https://github.com/xzcode/ex-agent/actions/runs/50724316023)，attempt 1 的 13 个 job 全部通过；实际发布时间为 **2026-12-21 12:09:24（Asia/Kuala_Lumpur）**。[公开 Release](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.3) 的 71 个附件与标签指向均已核验。范围见 [M42–M44 计划](docs/M42-M44-PLAN.md)，实际结果见[验收记录](docs/M42-M44-ACCEPTANCE.md)。

| 里程碑 | 本版实现 | 已核对的证据 | 状态 |
| --- | --- | --- | --- |
| M42 | 输入框附近的环境／Profile／模型选择；搜索浮层；首页按已选配置创建并发送；保留原有空会话创建 | 实际连接、路径及 Worker ID；一次创建／一次提交；认证或选择变化、迟到响应与草稿恢复；既有会话绑定和原生 New／Create 流程 | 已完成；同源完整矩阵与发布通过 |
| M43 | 按真实工作区／Worker／通用环境分组；同名目录显示足够父路径；单组及统一折叠；导航与专注模式；详情宽度 | 分组身份不混同；置顶单副本；已加载范围搜索与计数；布局与来源内偏好；显示操作不改变执行 | 已完成；同源完整矩阵与发布通过 |
| M44 | 当前 session／run 的工具差异记录；已应用／拟议／快照分类；完整差异统计及复制 | 实际 file_diff 预览不写入；失败／unknown 不成为应用记录；连续同文件调用独立；截断和不完整文本不伪造计数；查看／复制不额外执行 | 已完成；同源完整矩阵与发布通过 |

[verify job](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156523507551) 通过 **235 Rust／0 失败／0 忽略、50 前端／0 失败、13 条真实服务浏览器流程**。报告绑定 bacd、rc.3、dirty=false，真实服务与浏览器 sandbox 启用，live_provider=not_run。**12 张 Web 和 6 张原生图**均已逐张目视检查并原字节归档；[截图清单](docs/screenshots/m42/manifest.json)记录本次来源及摘要。完整 13-job 矩阵与 publisher 的 71 附件远端字节核验均通过，没有拼接旧源码结果。

M42–M44 复用既有 catalog、会话绑定、回执、当前运行身份与确切审批；Profile 不提升权限。本批不增加凭据写入、任意宿主文件管理、reasoning effort、自动审批、分支／worktree 或附件上传能力。差异是逐次工具记录，不是仓库净差异；查看不执行 Git。

历史分开保留：`82ea7f9` 的两次 Windows 恢复夹具失败；`36d62cd` 的 Windows 恢复 14／14 通过，但 CLI smoke 为帮助文本／零工具，另有 iOS 中文 OCR 子进程 30 秒超时、未产生判定，后续认证任务和包校验跳过。这些历史问题不写成当前源码仍待执行的旧任务，也不将旧成功换标为本轮通过。

恢复夹具改动归属 `36d62cd`：checkpoint 前默认 30 秒，提交成功后真实 renew 同 owner／epoch 为 1 秒，保留实际 kill／expiry、10 秒 cooldown 前置断言与全部 no-replay 检查。当前 `bacd` 新增严格 native argv `/chain` 报告检查，并将 iOS OCR 单次调用预算改为既有 120 秒可见性总期限的剩余时间，不延长期限、不减少四项检查或连续两帧要求。当前完整 CI、原图与发布均独立通过；此前 OCR 超时根因仍未确认。

五控制器本次独立验证全部通过：Windows portable 71／0，其余各 73／0，每个平台恢复 suite 14／14；Linux ARM 另有 26 项执行门禁通过。全部实际使用字面 `/chain` 并返回 600、三次模型响应和两次工具成功，source、rc.3 版本及包身份一致；公开包已随 publisher 完成远端字节核验。平台重复测试计数不与 verify 的 235 项累加。

四桌面与两款手机应用均通过本次实际任务、包身份及原图审阅。四桌面都独立验证了 179 字节 Markdown 导出；两手机均核对 HTTPS、可见 600、receipt、cursor=32、cleanup=true 和服务 exit 0。iOS 中英各两连续帧的四项检查均为 true，12 项脚本回归、7 项策略测试及 1 项真实 UI 测试通过，包内 Simulator 程序与实测安装哈希一致。Intel DMG 在同一 job 内首次因 Resource busy 失败，第二次使用独立输出路径成功；DMG 安装和代码封印通过，macOS Gatekeeper 仍为 rejected_unsigned_preview。生产签名、公证、物理设备和商店发行未由本次 RC 完成。 手机原生端到端范围是 HTTPS 登录、创建、发送、结果、回执和清理；确切审批与丢失响应由 Web 流程验证，持久重启恢复由 Runtime 测试验证。
## 第六阶段：长对话阅读、工具原文与快捷操作（M45–M47）

版本 **1.1.0-rc.4**，RC 范围已实现、通过同源码验收并[公开发布](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.4)。发布源码 `2705257443b36020df41c4625f28ab5ceaeb837d`，同一 [run 51565562404](https://github.com/xzcode/ex-agent/actions/runs/51565562404) 的成功执行证据分别来自 attempt 1 / 2 / 3 / 5；13 项必需门禁全部通过。未取得 runner 的取消记录与保留成功项的真正执行身份分开记录，见[验收](docs/M45-M47-ACCEPTANCE.md)。

| 里程碑 | 本版行为 | 已核对范围 |
| --- | --- | --- |
| M45 | 稳定阅读位置、对话内查找、前后匹配与返回最新 | 真实流式更新、分页 A→B→A、选区与长输出滚动、已加载范围 |
| M46 | 工具参数／输出原文、只读全文与复制、用户提示复用 | 实际字段、完整记录值、草稿追加／空输入恢复、输入法与长度保护、不自动提交 |
| M47 | 输入区加号菜单、操作与会话命令搜索、键盘导航 | 当前上下文可用项、会话／认证身份、短屏可达性和 slash 提示保留 |

235 Rust、59 前端和 16 条真实服务浏览器流程通过，18 张原图与 71 个公开附件已核验。原文复制不补全工具未返回内容；查找限已加载记录，阅读锚点仅本次页面内存。真实模型、生产签名、公证、物理设备、原生软键盘与商店发行继续按各自范围记录。[计划](docs/M45-M47-PLAN.md)与[原图清单](docs/screenshots/m45/manifest.json)提供完整来源。


## M48–M57：日常工作台深化与候选版汇总

M48–M50 随 [rc.5](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.5) 发布。M51–M56 实现执行活动、差异审查、并行任务中心、推理档位与上下文、只读能力清单和跨端导航，M56 分支完整工程及原生 CI 已通过。M57 收尾并汇总为 rc.6，当前发布状态以实际同源码完整矩阵和 Release 为准；不将分支 CI 当作最终发行证据。MCP 编辑/实际连接、动态授权、实时第三方模型及生产签名仍有独立边界。见 [M57 计划](docs/M57-PLAN.md)。
