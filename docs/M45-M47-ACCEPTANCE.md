# M45–M47 验收：长对话阅读、工具原文与快捷导航

状态：**RC 范围已完成并公开发布**。[1.1.0-rc.4](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.4) 的发布源码为 `2705257443b36020df41c4625f28ab5ceaeb837d`，tree `3dde78b6f60d74f58e0dd3a361345e27098b00af`；[run 51565562404](https://github.com/xzcode/ex-agent/actions/runs/51565562404)、attempt 1 / 2 / 3 / 5 的 13 项必需门禁全部通过。实际发布时间 **2026-12-24 20:06:14（Asia/Kuala_Lumpur）**，UTC 为 `2026-12-24T12:06:14Z`。publisher 验证了标签指向、完整的 71 个公开附件、文件尺寸和远端下载字节。截图及本文由后续文档提交归档；发布标签始终指向上述源码。

## 本轮实现

| 里程碑 | 实际行为 | 边界 |
| --- | --- | --- |
| M45 | 会话内稳定卡片及子节点复用；阅读锚点；当前对话查找、匹配记录前后导航；跟随实际阅读区的返回最新按钮 | 身份仍包含会话与 run／turn／step／attempt 或 call；只查找已加载记录；最近 12000 是事件窗口而非消息数量；锚点仅本次页面内存 |
| M46 | 工具参数和输出分别复制、只读全文预览；用户消息追加到草稿；空输入框 ↑ 召回最近用户提示 | 结构化值格式化为 JSON，不声称原始 HTTP 字节；不补全工具截断内容；不覆盖已有草稿、不自动提交；分页未追平或输入法组合期间不召回 |
| M47 | 输入区加号菜单与 Command/Ctrl+K 操作搜索；按上下文提供查看、导航和设置动作 | 查看不执行工具；不更改已有会话绑定；保留 `/chain` 等原始提示；旧弹窗不能影响新的会话或认证选择 |

设计、官方参考和约束见 [M45–M47 计划](M45-M47-PLAN.md)。当前服务协议、权限、精确审批、未知提交回执、未知副作用不重放和冻结课程均沿用既有边界。

## 同源码验收

[verify job 159371205844](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371205844) 已通过 **235 项 Rust、59 项前端测试和 16 条真实服务浏览器流程**，均为 0 失败、0 忽略／跳过。浏览器报告绑定本轮完整源码、`1.1.0-rc.4`、`dirty=false`、`real_service=true`、`browser_sandbox=true`；完成于 `2026-12-24T10:31:02.091Z`。

新增流程覆盖真实分段模型输出、分页历史的 A→B→A 阅读位置、旧工具节点／选区／滚动保持、原文复制、草稿复用、命令导航与 320px／短屏操作可达性。旧的认证、审批、丢失响应、跨端同步和分页元数据门禁全部保留。本轮同源码阅读锚点从 `-2708.265625` 恢复至 `-2708.40625`，误差 `0.140625` 像素，符合未放宽的 3 像素门槛。

12 张 Web 原图已逐张目视检查并按原字节存入 [m45](screenshots/m45/)，[原始报告](screenshots/m45/web-report.json) 保留各流程和图片的实际值。`ex-agent-web-evidence` artifact `17760131116` 为 1239201 字节，SHA-256 `19e1789d3160e1d28fc8e8c7efef16bbb61783a029b6e2fe1c57c6c63de4bf3c`；`ex-agent-web-client` artifact `17760092050` 为 1323845 字节，SHA-256 `3e365fe85ebaa3387af8a99d7dd18ed4c8484c65ac1cc0a0f31a529a26aa9fbe`。两个 artifact 均属于本次 run／源码。

Web 客户端 ZIP 为 85329 字节，SHA-256 `3265578bfd3b1d83273c48055e49fe01a15598cdd79a7f142a3d58d282c618d6`。已独立验证 manifest 的全部 13 个资产（ZIP＋12 图），图与 evidence 字节一致，包内 `app.js`／`domain.js`／`i18n.js`／`styles.css` 与发布源码逐字节一致。verify 日志中较早出现的 rc.3 是 Python 打包测试的临时 fixture，不作为本次产物。

### 完整矩阵

| 范围 | 本轮 job | attempt | 结果 |
| --- | --- | --- | --- |
| verify | [159371205844](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371205844) | 1 | success |
| package (ubuntu-24.04-arm, aarch64-unknown-linux-gnu) | [159373199866](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159373199866) | 1 | success |
| package (macos-15-intel, x86_64-apple-darwin) | [159373199878](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159373199878) | 1 | success |
| package (windows-2025, x86_64-pc-windows-msvc) | [159373199885](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159373199885) | 1 | success |
| package (macos-latest, aarch64-apple-darwin) | [159416467728](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159416467728) | 5 | success |
| package (ubuntu-24.04, x86_64-unknown-linux-gnu) | [159373199913](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159373199913) | 1 | success |
| clients / Desktop / x86_64-unknown-linux-gnu | [159371206509](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371206509) | 1 | success |
| clients / Desktop / x86_64-pc-windows-msvc | [159371206436](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371206436) | 1 | success |
| clients / Desktop / x86_64-apple-darwin | [159385352109](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159385352109) | 2 | success |
| clients / Desktop / aarch64-apple-darwin | [159371206535](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371206535) | 1 | success |
| clients / Android installable application | [159371206445](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371206445) | 1 | success |
| clients / iOS simulator and device archive | [159394432277](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159394432277) | 3 | success |
| publish | [159423956710](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159423956710) | 5 | success |

以上 13 项必需门禁均来自本次完整源码，分别保留实际 attempt。没有用历史平台结果、rc.3 二进制预验收或旧截图补齐本次发布门禁。

下列任务在未分配 runner 时被取消，没有执行步骤或应用验收；不能判为应用测试失败，也不能从等待时长确定取消主体或根因。随后只重试未完成任务及其依赖的 publisher，并改为逐项补跑；成功项保留其真实执行记录，没有改标为新一轮实测。最终 API 中沿用成功状态的 job ID 与真正执行 job ID 分别保存在审计中。

| attempt | 实际取消 job | 范围 | 经过时间 | 执行事实 |
| --- | --- | --- | --- | --- |
| 1 | [159371206245](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371206245) | clients / iOS simulator and device archive | 901 秒 | 未分配 runner，未执行 |
| 1 | [159371206489](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371206489) | clients / Desktop / x86_64-apple-darwin | 901 秒 | 未分配 runner，未执行 |
| 1 | [159373199886](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159373199886) | package (macos-latest, aarch64-apple-darwin) | 901 秒 | 未分配 runner，未执行 |
| 2 | [159385351536](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159385351536) | clients / iOS simulator and device archive | 902 秒 | 未分配 runner，未执行 |
| 2 | [159385353174](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159385353174) | package (macos-latest, aarch64-apple-darwin) | 902 秒 | 未分配 runner，未执行 |
| 4 | [159408134963](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159408134963) | package (macos-latest, aarch64-apple-darwin) | 901 秒 | 未分配 runner，未执行 |

[取消记录](screenshots/m45/ci-cancellations.json)保留实际时间、来源和未知字段，`cancellation_reason`／`cancellation_actor` 均未臆测。

### 原生应用与原图

四桌面分别完成真实安装、原生窗口任务、600 结果、提交回执、连续事件、确认清理与实际 Markdown 导出。每份导出均为 179 字节，SHA-256 `ab7db7e9d51e5e30ca2650264907b7235e4f8a6907bc86f77ff4c13f04c66499`。桌面报告的 12 项检查包含 `event-cursor`，但未持久化具体游标值，不能为桌面填写手机的 `32`。原生进程 exit 0、所拥有服务的 shutdown confirmed 均有记录；独立服务退出码并非每份桌面证据都有单独字段。

Android 与 iOS 均完成真实 HTTPS 任务，模型为 mock。两份原生记录均核对 600、原请求回执、事件游标 32、cleanup confirmed 与服务 exit 0。Android APK 实读 versionName=`1.1.0-rc.4`、versionCode=4、内嵌完整源码，7 项 JUnit 测试全部通过；开发签名、禁用明文流量等包身份按实际文件检查。iOS 包内 Simulator 程序与 UI 验收所用程序保持同一哈希，设备归档保持未签名边界。

| 本轮原图 | job | evidence artifact | package artifact | 原始尺寸 |
| --- | --- | --- | --- | --- |
| [ex-agent-linux-x64-native-workspace.png](screenshots/m45/ex-agent-linux-x64-native-workspace.png) | [159371206509](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371206509) | 17760336385 | 17760391326 | 1440×1000 |
| [ex-agent-windows-x64-native-workspace.png](screenshots/m45/ex-agent-windows-x64-native-workspace.png) | [159371206436](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371206436) | 17760272998 | 17759748256 | 1024×768 |
| [ex-agent-macos-intel-native-workspace.png](screenshots/m45/ex-agent-macos-intel-native-workspace.png) | [159385352109](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159385352109) | 17761124697 | 17762283359 | 1920×1080 |
| [ex-agent-macos-arm64-native-workspace.png](screenshots/m45/ex-agent-macos-arm64-native-workspace.png) | [159371206535](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371206535) | 17761376045 | 17761256410 | 1024×768 |
| [ex-agent-android-native-task.png](screenshots/m45/ex-agent-android-native-task.png) | [159371206445](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159371206445) | 17759567740 | 17760266962 | 1080×2400 |
| [ex-agent-ios-native-task.png](screenshots/m45/ex-agent-ios-native-task.png) | [159394432277](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159394432277) | 17762718902 | 17763437503 | 1206×2622 |

所有 native artifact 与包资产均由平台审核者验证尺寸、摘要、版本和源码；原图与分发包中的图逐字节一致。root 亲自查看了全部 6 张原生图及 12 张 Web 图；[清单](screenshots/m45/manifest.json)保留完整图片摘要与 artifact 摘要。原生 evidence 并未统一记录 `dirty`，因此不从完整源码或包身份倒推出 `dirty=false`；该标记仅用于确实记录此字段的 Web 报告。

实际观察保留在本轮记录中：Android 模拟器的 PixelLauncher 曾出现 ANR，既有夹具只执行了一次关闭恢复，之后 EX Agent 原生任务和两张截图均正常。Windows 的 1024×768 原始 CI 桌面中，系统任务栏覆盖了保存提示的下沿和页脚；任务结果及发送按钮仍可见。图片保留这些原始系统界面，没有裁剪或美化，也不据此宣称所有桌面尺寸完全无遮挡。

### 控制器

| target | Rust 通过／失败／忽略 | 恢复 | 原生字面 `/chain` | 控制器包 SHA-256 |
| --- | --- | --- | --- | --- |
| aarch64-unknown-linux-gnu | 99／0／0 | 14／14 | 600，3 次响应，2 次成功工具 | `19eb885821a5ea2f38211f93db3eaf2965b44ef35cd201fdd364020f336576ac` |
| x86_64-apple-darwin | 73／0／0 | 14／14 | 600，3 次响应，2 次成功工具 | `58557a948218c55d6fdbad2ef56bf48a342ca7b8da795e1dc89eb2d661fda0ba` |
| x86_64-pc-windows-msvc | 71／0／0 | 14／14 | 600，3 次响应，2 次成功工具 | `1e70d422a486d090e71cc7815d092d8e130ab23a18c4feb4011d76888e83061e` |
| aarch64-apple-darwin | 73／0／0 | 14／14 | 600，3 次响应，2 次成功工具 | `3f358a6eca30c322fd5867dc296213c13031ad764620991bdcec0088df1cc89c` |
| x86_64-unknown-linux-gnu | 73／0／0 | 14／14 | 600，3 次响应，2 次成功工具 | `761b91127a59e77a715dd50ff5e7cd052da8782860152f33806504191cd2117f` |

Linux ARM64 的 99 项包含通用 73 项与额外 26 项本机隔离／PTY／Worker／API 执行检查。各平台重复用例不与 verify 的 235 项相加。五个控制器日志均记录真实 native argv、唯一完成报告、`--version` 的 rc.4 和包内完整源码；这里的模型仍是离线确定性模型。发布器另对实际压缩包与全部公开下载字节执行校验。

### 公开发布

[publisher job 159423956710](https://github.com/xzcode/ex-agent/actions/runs/51565562404/job/159423956710) 的最终记录为 `published_verified_release`，`verified_assets=71`。独立读取 Release API 确认 `draft=false`、`prerelease=true`、71 个附件均为 uploaded；标签解析到本轮源码，附带资产集合与 publisher 的完成记录一致。发布页：[EX Agent 1.1.0-rc.4](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.4)。

这份文档记录 RC 的实际分发状态。真实模型、生产签名、公证、物理设备和商店发行仍按下文边界分别处理。

模型为内置 mock 与本机 Chat Completions 协议 fixture；Rust 服务、Runtime、Worker、文件读取与工具执行实际运行。没有新增 live provider 成功声明。浏览器固定短视口不等于系统软键盘或物理手机测试。

## 预验收发现及修复

预验收使用隔离工作树和既有 rc.3 引擎二进制，报告保留 `dirty=true` 与实际版本；它用于发现共享界面问题，不能替代上面的 rc.4 同源码矩阵。

1. 长历史分多页返回时，同一模型卡片会先出现部分流式内容，再出现完整正文。阅读锚点因此保留至 `has_more=false`；即使最后一页只包含生命周期事件，也会完成恢复状态清理。空输入召回同样等待历史追平。
2. 实际失败位置距底部 65 像素；原 100 像素跟随阈值误把回看视为跟随，切回后偏移 65.14 像素。产品改用 8 像素末尾容差，并在保存时核对实际距离。原 3 像素验收容差保留；修复后的预验收恢复误差约 0.14 像素。没有为此删除卡片动画或放宽断言。
3. 修复后，预验收前 15 条通过并生成 12 张原图；最后旧分页流程的 `count()` 与 `isDisabled()` 两次异步定位之间，最终页按钮已正常移除，导致测试等待不存在的按钮。现在通过同一次 DOM 读取判断按钮禁用或消失，保留尾会话、另一设备元数据刷新和 prototype 名称会话的后续断言。完整结果以本轮 CI 为准。

## 分发边界

Android 为开发签名 APK；iOS 为 Simulator 应用与未签名设备归档，不包含已签名 IPA／TestFlight。macOS 未完成 Developer ID 公证。生产签名、物理设备、商店发行和真实模型分别记录。Windows/macOS 的受限文件与进程任务仍使用配置好的 Linux Worker。

原生端到端任务覆盖 HTTPS／本机启动认证、创建、发送、600 结果、回执与服务清理；Web 流程另验证审批和丢失响应，Runtime 测试验证持久恢复。不能把这些不同范围合并为每个平台都验证了全部恢复与审批路径。
