# EX Agent 1.1.0-rc.6

M51–M57 汇总候选版，面向独立 Web、Windows、macOS、Linux、Android 与 iOS 客户端。上一公开版本为 [v1.1.0-rc.5](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.5)。本版必须通过本次确切源码的完整工程、原生任务、包身份及发布门禁；发布状态以实际 Release 与 CI 为准。

下载安装与宿主模型设置见 [客户端快速开始](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.6/docs/CLIENT-QUICKSTART.md)。详细阶段记录见 [M57 汇总计划](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.6/docs/M57-PLAN.md)。

## 本版变化

| 阶段 | 功能 |
| --- | --- |
| M51 | 本轮执行活动、模型请求/重试、工具状态与记录筛选；不推测工作量百分比 |
| M52 | 文件与变更类型筛选、完整 unified diff 的新旧行号、差异原文与独立审查 |
| M53 | 跨会话和工作区的任务中心；独立草稿、状态筛选及任务导航 |
| M54 | 宿主显式配置 OpenAI Responses 推理档位；上下文估算和模型报告 Token 分开显示 |
| M55 | 工具与扩展中心：工具、已加载 Skills、宿主 MCP 配置及本轮实际授权历史 |
| M56 | 窄桌面单栏详情、宽窗口分栏、手机详情路由与键盘布局、原生刷新保留规范会话路由 |
| M57 | 统一选择态、阶段颜色和键盘焦点；用原生 meter 避免 CSP 阻止占用条；各平台版本及打包身份统一 |

本轮不启用 Web/SDK MCP 连接和动态授权配置：工具与扩展中心是只读清单。推理档位只显示宿主已配置的连接；既有会话仍绑定原连接，选择其他档位需确认新会话。上下文估算不等于供应商的实际 Token 限额；不完整的报告不会被写为完整总量。差异来自逐次工具回执，不冒充整个仓库净差异。历史授权不授予下一次操作。

## 验收及分发

M56 的 [分支 CI](https://github.com/xzcode/ex-agent/actions/runs/52071282012) 中 7 个工程/原生任务全部通过，但不是本版发布源码的完整矩阵。本版要求 23 条真实服务浏览器流程、12 张原始 Web 截图、四个桌面安装验收、Android 与 iOS Simulator 的真实认证任务以及五个控制器构建。发行器必须检查确切源码、版本、附件及远端 SHA-256，不能把历史结果换标为本版结果。

Android versionCode 与 iOS CURRENT_PROJECT_VERSION 均为 6，iOS MARKETING_VERSION 为 1.1.0。Android 仍为开发签名 APK；iOS 为 Simulator 应用及未签名设备归档，不提供已签名 IPA 或 TestFlight；macOS 未公证。Windows/macOS 工作区受限执行仍使用配置的 Linux Worker。当前 LIVE-ACCEPTANCE.json 保持 pending；真实外部模型、物理设备及生产签名和商店发行未在此 RC 声称通过。

本版不修改原有精确审批、会话绑定、回执、unknown 不重放、CSRF、TLS 及隔离机制。M01–M10 冻结课程不变。
