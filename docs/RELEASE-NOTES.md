# EX Agent 1.1.0-rc.5

本候选版推进 M48–M50，完善草稿与发送方式、分组设置、快捷键发现和阅读字号。Web、Windows、macOS、Linux、Android 与 iOS 继续使用共用工作台。分发仍需本次源码的 19 条浏览器流程与全平台门禁全部通过；实际通过结果以本次 CI 和发行清单为准。

下载安装与模型配置见 [客户端快速开始](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.5/docs/CLIENT-QUICKSTART.md)，实现范围与验收要求见 [M48–M50 计划](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.5/docs/M48-M50-PLAN.md)。[M45–M47](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.5/docs/M45-M47-PLAN.md) 的阅读、查找与工具原文能力继续保留，上一候选版的通过记录不能替代本版验收。

## M48：保护草稿并选择发送方式

首页建议在已有草稿后追加模板，保留原有中英文、多行文字和会话草稿；点击建议不会创建会话或发送任务。追加仍受现有输入长度限制，失败时保留原草稿。

“设置 → 通用”可选择发送方式：

| 发送方式 | 发送 | 换行 |
| --- | --- | --- |
| 默认组合键模式 | Command/Ctrl+Enter，或发送按钮 | Enter |
| Enter 模式 | Enter、Command/Ctrl+Enter，或发送按钮 | Shift+Enter |

输入法组合、键盘重复事件和已被其他操作处理的按键不触发发送。两种模式都使用原有提交及持久回执路径。切换主题、语言、发送方式或阅读字号时保留草稿选区和输入框内部滚动位置。

## M49：设置与快捷键更容易找到

设置分为“通用、阅读、模型、关于”，可通过 Command/Ctrl+, 打开，并用方向键、Home/End 在分类间移动。模型页展示宿主提供的连接；模型凭据、允许项与执行环境仍由宿主配置。

设置中的“快捷键”、输入框快捷键提示和 Command/Ctrl+/ 可打开快捷键帮助。帮助支持按动作名称或键名搜索，显示作用范围和无匹配反馈，并随发送方式更新提示。

Command/Ctrl+K 从其他弹窗直接切换到操作与会话搜索；面板已打开时再次按下则关闭。命令列表增加 Home/End，关闭后返回可用控件。搜索、查看和设置不提交任务，不批准工具动作；原始斜杠提示仍原样走现有发送路径。

## M50：分别调整正文与代码字号

“设置 → 阅读”提供聊天正文 14／16／18px、代码 12／14／16px，默认分别为 14px 和 12px。选择后立即更新预览、消息和结果正文，以及 Markdown 代码、工具日志、差异和工具全文等阅读区域。“恢复默认字号”只恢复这两项，不修改发送方式、主题或语言。

阅读字号不缩放整个界面，也不改变输入框字号。手机文本输入区域保持至少 16px。字体变化时尽量保持当前消息的阅读位置，不保证原文字行仍位于同一像素。

发送方式和字号保存于**当前浏览器来源**，同一来源刷新后可恢复，不跨浏览器或设备同步。桌面应用每次启动使用动态 loopback 来源，因此不承诺偏好跨桌面重启保存。会话阅读锚点仍只在本次页面内存中，不跨刷新保存。

## 参考依据

本批于 **2026-12-25** 核对官方 [Settings](https://learn.chatgpt.com/docs/reference/settings)、[Commands](https://learn.chatgpt.com/docs/reference/commands) 和 [更新日志](https://learn.chatgpt.com/docs/changelog)，参考设置分组、阅读偏好、命令导航与快捷键发现。EX Agent 的字号档位、草稿保护和执行边界按自身实现确定。

可明确定位的最新 Codex App 编号条目为 **26.1209（2026-12-10）**；**0.180.0（2026-12-23）是 CLI 版本**。当前官方材料可能覆盖多个产品表面，本批不把 CLI 版本当作 App 版本，也不声称逐像素复刻某个安装 build。

## 验收与分发状态

本地 JavaScript 单元测试 **66 条已通过**。本批浏览器门禁要求 **19 条真实服务流程、12 张原始 Web PNG**：保留原 16 条流程，增加草稿与发送偏好、设置与快捷键发现、阅读偏好与短屏布局。具体通过结果以本次 CI 和发行清单为准，本地单元测试不替代浏览器与全平台验收。

浏览器验收继续使用实际 Rust 服务、Runtime、Worker 和工具，模型来自内置 mock 或本机协议 fixture。四种桌面、Android、iOS Simulator 与五种控制器仍须完成本次同源码的实际任务、安装或包身份、回执、清理与摘要核验。公开附件须由 publisher 逐个下载核验后才完成发布。

版本为 **1.1.0-rc.5**，Android versionCode 与 iOS CURRENT_PROJECT_VERSION 均为 **5**；iOS 系统版本仍为 **1.1.0**。[LIVE-ACCEPTANCE.json](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.5/docs/LIVE-ACCEPTANCE.json) 保持 pending，本轮没有新增真实模型通过声明。

Android 为开发签名 APK；iOS 为 Simulator 应用和未签名设备归档，没有已签名 IPA 或 TestFlight；macOS 尚无 Developer ID 公证。生产签名、物理设备与商店发行分别验收。Windows/macOS 受限文件和进程任务仍使用已配置的 Linux Worker。精确审批、CSRF、未知提交不重放、未知副作用不自动重试、session/run 身份和固定会话绑定继续保留。M01–M10 冻结课程没有改动。
