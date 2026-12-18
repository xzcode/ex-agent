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

当前：M11–M20 代码与离线工程验收完成。统一 Runtime、四类 HTTP/SSE 适配器、SQLite 会话与恢复、上下文窗口、事件/取消/预算、异步工具注册与发现、精确动作授权和隔离探测均已实现。真实厂商 API smoke 单列待验收。M21–M30 保持规划状态；后续里程碑以实际实现、测试和功能验收为准。

| 阶段 | 范围 | 目标 |
|---|---|---|
| E1 | M11–M15 | 独立 Rust Workspace、统一模型协议、OpenAI/Claude/兼容 API/Gemini |
| E2 | M16–M20 | 持久化、上下文、执行控制、工具发现、权限与隔离 |
| E3 | M21–M25 | 文件、Shell、Git、MCP、Skills 与 Agent Profiles |
| E4 | M26–M30 | Worker、子 Agent、SDK/API、EX Pilot 接入、评测与发布 |

M16–M20 交付说明：[使用指南](docs/ENGINE_GUIDE.md) / [验收记录](docs/M16-M20-ACCEPTANCE.md)。M11–M15 的历史验收另行保留。前十课源码和原有 workflow 保持不变。

下一步 M21：受限文件读写、目录/代码搜索、局部 patch 和 Diff。必须先接入真正约束工作区访问的执行后端，再开放工具；当前 native callback 不被当作 OS 沙箱，审批不能覆盖隔离缺失。
