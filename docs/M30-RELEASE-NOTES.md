# EX Agent 1.0.0：M26–M30

本版将原有 Agent Runtime 扩展为可独立运行、通过 Rust SDK 嵌入以及通过 HTTP API 集成的执行引擎。

- M26：本地/远程 Linux Worker，真实工作区、隔离进程、二进制产物传输、Bearer 鉴权和持久化 intent/outcome。
- M27：每个子 Agent 独立 Runtime/会话，宿主控制的依赖图、权限和预算收紧、资源冲突协调、取消与结果聚合。
- M28：共享 host 组装、Rust SDK、API v1、请求幂等、事件 cursor、精确动作审批、显式恢复和清理状态。
- M29：独立 CLI 的 Worker/状态入口，以及 EX Pilot 的 `ex-agent-api` Runtime 适配。Pilot 通过结构化 API 接入，不解析 CLI 输出。
- M30：五个平台的原生构建/打包、校验和、支持矩阵、运维说明和依据实际验证结果的发布门禁。

执行端目前支持符合探测条件的 Linux。macOS/Windows 控制器使用远程 Linux Worker；本地沙箱尚未实现。Office 产物仍为真实 Markdown/CSV。MCP 支持既有明确协议子集。详见 [验收记录](M26-M30-ACCEPTANCE.md) 和 [部署/支持说明](RELEASE.md)。

OpenAI Responses / `gpt-6-luna` 已完成独立真实验收：Basic 3 次模型请求与 2 次工具调用；Coding 5 次请求与 4 次工具调用，实际隔离测试先失败、修复后通过且测试文件未改；Office 6 次请求与 5 次工具调用，真实 Markdown/CSV 读回与独立求和通过。合计 14 次请求、11 次工具调用，清理已确认。[脱敏原始证据](M30-LIVE-ACCEPTANCE.json) 保留实际受测候选提交与二进制 SHA；正式版仅升级本工作区版本号，源码指纹与受测实现一致。

真实模型 API 验收与离线工程验收独立记录。本次 live 通过范围为上述 OpenAI Responses 连接和模型；Chat Completions、Claude、Gemini 及其他模型不能据此标为已完成真实验收。正式版发布仍要求同提交五平台构建、归档和附件校验全部通过。
