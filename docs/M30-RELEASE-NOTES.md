# EX Agent：M26–M30

本版将原有 Agent Runtime 扩展为可独立运行、通过 Rust SDK 嵌入以及通过 HTTP API 集成的执行引擎。

- M26：本地/远程 Linux Worker，真实工作区、隔离进程、二进制产物传输、Bearer 鉴权和持久化 intent/outcome。
- M27：每个子 Agent 独立 Runtime/会话，宿主控制的依赖图、权限和预算收紧、资源冲突协调、取消与结果聚合。
- M28：共享 host 组装、Rust SDK、API v1、请求幂等、事件 cursor、精确动作审批、显式恢复和清理状态。
- M29：独立 CLI 的 Worker/状态入口，以及 EX Pilot 的 `ex-agent-api` Runtime 适配。Pilot 通过结构化 API 接入，不解析 CLI 输出。
- M30：五个平台的原生构建/打包、校验和、支持矩阵、运维说明和依据实际验证结果的发布门禁。

执行端目前支持符合探测条件的 Linux。macOS/Windows 控制器使用远程 Linux Worker；本地沙箱尚未实现。Office 产物仍为真实 Markdown/CSV。MCP 支持既有明确协议子集。详见 [验收记录](M26-M30-ACCEPTANCE.md) 和 [部署/支持说明](RELEASE.md)。

真实模型 API 验收与离线工程验收独立记录。RC 在 live 验收补齐前保持 prerelease；仅实际通过的连接/模型会标记为已验证。
