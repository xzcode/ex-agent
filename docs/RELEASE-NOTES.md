# EX Agent 1.1.0-rc.1

本候选版引入 EX Agent 自己的桌面、Web、Android 和 iOS 客户端，推进 M31–M38 产品阶段。客户端直接连接本仓库服务，原 M11–M30 引擎、持久化与精确审批继续共用。完整发布必须通过当前提交的工程、真实界面与原生安装验收；候选版保留 prerelease 标记。

本文件记录本候选版的实现与交付范围。各平台是否已通过安装、界面和认证任务验收，以该次构建的验收记录及分发清单为准；发布流水线只有在同一提交的全部强制产物通过后才公开候选版。里程碑状态见 [ENGINE_ROADMAP.md](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.1/docs/ENGINE_ROADMAP.md)。

下载安装与模型、宿主配置见[客户端快速开始](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.1/docs/CLIENT-QUICKSTART.md)。原始界面截图与产物校验清单随 Release 附件提供。

## 独立工作台与交互

- 新建会话可以选择宿主允许的模型连接、Profile 和执行环境。默认离线模型明确标注，真实模型凭据留在宿主。
- 会话列表支持搜索、状态筛选、命名与归档；Command/Ctrl+K 快速查找，输入区支持 Command/Ctrl+Enter 与中文输入法保护。
- 对话、工具活动、结果和确切动作审批具有独立视图；手机布局提供任务、对话、活动、结果入口。
- 亮色／深色与中英文界面共用同一套组件，布局适配桌面、手机和较短屏幕。
- 同一服务的会话与持久事件可以在多设备读取。并发名称修改采用 revision 检查，归档不会取消任务。
- 提交确认丢失时保留原请求并查询持久回执，未知结果不自动重发；旧页面、旧弹窗与过期历史请求不会覆盖新的交互状态。

## 独立桌面及手机工程

Windows、macOS Intel/Apple Silicon 和 Linux x86_64 桌面包捆绑自己的服务及 Web 资源。每次启动使用一次性本机引导交换，服务由桌面进程拥有并执行明确关闭清理，访问凭据不进入 URL 或页面脚本。

Android Kotlin 与 iOS SwiftUI 工程具有独立产品身份、连接管理、返回刷新及前后台处理，通过正常系统 TLS 连接 EX Agent 的 HTTPS 工作台。手机应用不在本地运行 Linux 执行沙箱，任务由所连接宿主或 Worker 执行。

## 服务与发布

新增浏览器登录、HttpOnly 会话、CSRF 检查及明确来源约束；API v1 保持原认证入口。新增会话索引、并发安全的名称／归档元数据，以及请求回执查询。前端只获得宿主允许的模型、角色和环境目录，不接收模型密钥。

发行收集器要求五种控制器目标、四种桌面安装包、Android、iOS 和 Web 来自同一提交和版本。原生任务验收必须完成认证及实际任务，手机嵌套包、许可证、文件摘要与原始界面截图一并核验。缺包、未知原生任务结果、版本不属于提交、摘要不匹配或已有 tag 指向其他提交均会阻止发布。

## 验收与支持边界

当前 [LIVE-ACCEPTANCE.json](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.1/docs/LIVE-ACCEPTANCE.json) 为 `pending`，没有当前源码的真实模型通过声明。浏览器与原生界面验收使用实际服务、Runtime 和工具，模型决定由确定性 mock 或本机协议 fixture 提供。历史 [M30 报告](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.1/docs/M30-LIVE-ACCEPTANCE.json) 原样保留，不用于放行当前稳定版。

本候选版的手机分发目标为 Android 开发签名 APK、iOS 模拟器应用和未签名设备归档。iOS 真机安装／TestFlight 需要 Apple 签名，macOS 预览尚无 Developer ID 公证，Android 生产签名与商店发布分别记录。模拟器通过不能代替真机或商店验收。

本地受限工作区及进程执行仍以 Linux 为执行端，macOS／Windows 使用宿主配置的 Linux Worker。主机模型、项目与 Worker 的管理配置仍由宿主文件承担，当前 GUI 选择已经配置的连接。不同服务的数据不会自动合并。M01–M10 冻结课程保持独立。

使用、构建、验收与下载范围参见 [CLIENTS.md](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.1/docs/CLIENTS.md)、[clients-native.md](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.1/docs/clients-native.md)、[M31–M38 计划](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.1/docs/M31-M38-PLAN.md)及[发布指南](https://github.com/xzcode/ex-agent/blob/v1.1.0-rc.1/docs/RELEASE.md)。
