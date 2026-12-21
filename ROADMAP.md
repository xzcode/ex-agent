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

EX Agent 在自己的仓库维护产品界面与原生客户端。EX Pilot 作为可选的公共 API 使用者，不替代本阶段产品交付。**1.1.0-rc.1** 已于 2026-12-20（Asia/Shanghai）公开发布，M31–M38 的 RC 交付范围已完成；同源码验收见 [验收记录](docs/M31-M38-ACCEPTANCE.md)。阶段范围和逐项门槛见 [M31–M38 计划](docs/M31-M38-PLAN.md)。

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

开发版本 **1.1.0-rc.2**。参考 Codex 和 WorkBuddy 官方操作说明，推进任务优先输入、模型／环境沿用、常用任务置顶、状态入口、真实运行阶段和本轮结果隔离；当前处于实现与验收阶段。范围、身份／恢复约束和交付门槛见 [M39–M41 计划](docs/M39-M41-PLAN.md)。
