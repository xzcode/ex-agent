# M31–M38：EX Agent 独立客户端

记录日期：2026-12-20（Asia/Shanghai）。原始历史基线 `2b99e12fd600ef2fe0ebc649a870960b639a6217`；发布版本 `1.1.0-rc.1`；发布源码 [`5849e7fd11ce7db007b87413b576a47227338501`](https://github.com/xzcode/ex-agent/commit/5849e7fd11ce7db007b87413b576a47227338501)。

**验收结论：M31–M38 的开发候选交付范围已完成并公开发布。** 同源码工程、实际客户端任务与发行结果见 [CI run 50530176544](https://github.com/xzcode/ex-agent/actions/runs/50530176544)、[验收记录](M31-M38-ACCEPTANCE.md)和 [本次 RC Release](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.1)。当前源码 live、生产签名、公证、物理设备和商店发行保持独立状态。

本轮按用户要求在 `xzcode/ex-agent` 内完成独立产品。EX Pilot 的已有客户端属于另一个产品，其截图、通过记录和发布包不能作为 EX Agent 的验收证据。保留 M01–M10 学习代码和 M11–M30 既有引擎；CLI、SDK、HTTP 与新客户端使用同一个自研 Runtime。

## 阶段与验收

| 阶段 | 实现范围 | 必需证据 | RC 验收结果 |
| --- | --- | --- | --- |
| M31 | EX Agent 独立品牌、设计变量、明暗主题、中英文和可访问控件；会话/对话/详情工作台 | 本仓库实际页面截图，键盘、焦点、空/错误/运行状态检查 | 通过：独立工作台与交互 |
| M32 | Windows、macOS Intel/Apple Silicon、Linux 桌面应用；捆绑 EX Agent 服务，拥有自身进程与私有数据目录 | 对应平台安装包、启动/退出检查、包内源码身份；本地执行能力按原引擎平台边界披露 | 通过：四桌面安装、任务、清理与实际导出 |
| M33 | 独立 Web 工作台；同源浏览器认证、模型/环境选择、任务与审批 | 实际 EX Agent 服务上的浏览器流程，不能用静态展示替代连接 | 通过：真实同源服务的 Web 流程 |
| M34 | EX Agent Android 应用；连接管理、系统 WebView 任务页和生命周期 | APK、包身份、模拟器安装/交互、认证任务链路及原图 | 通过：debug APK 与 Emulator 任务 |
| M35 | EX Agent iOS 应用；连接管理、WKWebView 任务页和生命周期 | 模拟器与设备构建、包身份、模拟器交互及原图；设备签名/真机/商店分别记录 | 通过：Simulator 任务与未签名设备 archive 构建 |
| M36 | 跨端会话索引、持久事件、原始输入、提交回执与恢复 | 两个独立客户端访问同一真实服务；重连/重复请求/不确定结果不重放检查 | 通过：同服务多客户端与不确定回执 |
| M37 | 会话查找、状态筛选、模型/环境选择、工具/审批详情、手机导航和短屏输入 | 完整浏览器回归与桌面/手机截图，操作作用域和实际能力准确 | 通过：浏览器及实际原生操作 |
| M38 | 全平台打包、版本与校验和、交接和发布流程 | 最终同源码工程门禁、完整产物/清单、实际发布结果；签名、公证、真机和 live 结果不得由编译推断 | 通过：同源码全平台门禁与公开 RC |

本文件保留阶段范围与门槛；最终源码验收与历史本地预检在 [M31-M38-ACCEPTANCE.md](M31-M38-ACCEPTANCE.md) 分别记录。当前交付为 RC，稳定版仍要求当前源码通过 Basic、Coding、Office 真实模型验收；[LIVE-ACCEPTANCE.json](LIVE-ACCEPTANCE.json) 仍为 `pending`，历史 M30 通过记录保持独立。首次安装与模型／宿主配置见 [快速开始](CLIENT-QUICKSTART.md)，控制器压缩包包含该指南；原生安装器用户可查阅在线指南。

## 客户端与权限设计

- `apps/web` 为 EX Agent 自有静态 ESM/CSS 客户端，由服务端固定白名单提供资源；不依赖 EX Pilot。
- 既有 `/v1` Bearer 客户端协议保持原语义。新增 `/api/v1` 人机界面采用同源、HttpOnly 会话和 CSRF，浏览器不持久化宿主 Bearer。
- 桌面端捆绑本仓库的 `ex-agent-service`。由本应用创建的子进程使用临时 loopback 端口、私有数据目录和一次性引导交换；退出按拥有关系停止服务并确认清理。
- Web、Android 和 iOS 连接同一个已配置的 HTTPS 服务时共享该服务的持久会话和事件。桌面应用拥有自己的本地服务和私有数据，动态 loopback 地址不是手机连接地址；不同独立服务之间不自动合并数据。移动端应用负责连接、来源检查与生命周期，任务执行留在所选宿主／Worker；不承诺手机本地沙箱。
- 配置与 catalog 由宿主定义，客户端不能用任意路径、模型名或工具声明扩大权限。工作区写入、进程和外部工具继续按确切指纹审批。
- 断线只说明客户端未收到结果；读取持久回执，不自动重发未知副作用。会话索引不替代持久事件和 Runtime 的审计状态。
- Windows/macOS 控制器的文件及进程执行沿用已配置 Linux Worker。没有隔离后端时保持明确拒绝。

## 竞品参考与本轮取舍

Codex 的远程流程强调从手机选择工作上下文、查看执行状态与审批；WorkBuddy 的任务管理强调查找、状态提示和继续已有工作。本轮将这些常用操作映射到 EX Agent 已有的引擎能力，并提供独立的客户端，不声明功能覆盖全部竞品。

官方参考：

- https://developers.openai.com/blog/mastering-codex-remote-for-engineering
- https://www.codebuddy.cn/docs/workbuddy/Task-Management
- https://www.codebuddy.cn/docs/workbuddy/Create-Task

## 证据与交付约束

本次 Android 提供 debug 签名 APK；iOS 提供 Simulator 应用与未签名设备 archive，不提供已签名 IPA 或 TestFlight；macOS 包尚未完成 Developer ID 公证。手机验收在模拟器执行，物理手机、生产签名和应用商店发行未由本次 RC 完成。构建、模拟器任务、真实模型和发布结果分别记录；M31–M38 的完成状态仅在本计划定义的 RC 范围内成立。
