# EX Agent 1.0.1-rc.1

这是 v1.0.0 发布后的开发候选版本，集中改善现有 CLI 的信息层次、输入提示和可审阅性。发布流程将其标为 prerelease，并保留原稳定版。

## 命令行体验

- 输入输出均为终端、没有 `--prompt` 或 `--events` 时，提供会话概览、分组帮助、清晰状态、用量和运行摘要。
- `/connections` 标记当前连接；mock 明确标记为离线模拟，未报告用量保持未知。
- `/pending` 展示完整缩进 JSON，保留审批动作、参数、范围及全部指纹；批准仍只适用于确切动作。
- 交互模式下拼错或参数缺失的 slash 命令就地提示。`/say TEXT` 可发送以斜杠开头的正文。原有 mock 演示命令继续可用。
- 管道、重定向、`--prompt` 和 `--events` 保留既有输出与输入语义、退出码；没有新增全屏 TUI。
- 发布包包含英文与中文 README、当前发布说明和 CLI 离线验证说明。

## 验收与发布范围

当前真实模型证据是 [LIVE-ACCEPTANCE.json](LIVE-ACCEPTANCE.json)，状态为 `pending`，检查项为空。本版本没有新的真实模型通过声明，也不代表新的稳定版验收。

原 [M30 发布说明](M30-RELEASE-NOTES.md)与 [M30 真实模型报告](M30-LIVE-ACCEPTANCE.json)完整保留为 v1.0.0 的历史证据；其中的通过状态只对应其被测源码。后续版本使用独立的当前验收入口，不能借历史报告取得通过。

候选版仍须通过完整 Linux 工程门禁和五平台原生构建、测试、打包及产物校验。新增 Linux PTY 检查实际验证本地提示、脚本兼容、错误批准拒绝以及确切批准后的文件执行，模型仅使用确定性 mock 或本机 HTTP 夹具。详细源码范围与已执行结果见 [CLI-UX-VERIFICATION.md](CLI-UX-VERIFICATION.md)。离线通过不等于真实 provider 验收。

稳定版仍必须具备与当前源码一致的 Basic、Coding、Office 真实验收和清理证明。即使版本是 RC，当前证据若声称 `passed`，也必须通过既有源码指纹检查；过时报告仍被拒绝。

## 能力边界

执行引擎、Core、Host、provider、精确审批、恢复、SDK 和 HTTP/Worker 协议没有增加新行为。M01–M10 冻结课程和已完成 M30 记录不变。工作区文件与进程执行仍要求 Linux 执行端；macOS 与 Windows 控制器使用宿主配置的 Linux Worker。终端展示不增加其他平台的原生执行沙箱，也不改变 EX Pilot 的公共 API 集成。
