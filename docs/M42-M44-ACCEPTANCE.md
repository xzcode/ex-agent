# M42–M44 验收与交接（1.1.0-rc.3 已发布）

版本 **1.1.0-rc.3 已公开发布**。发布源码 `bacd975bf169e89132ce263ba4550d85b84d3c7a` 的工程、Web、四桌面、两手机、五控制器和公开发布均完成独立验收。完整 run 的 13 个 job 在 attempt 1 全部成功，71 个公开附件通过远端字节核验，18 张原图已逐张审阅并按原字节归档。旧 `82ea` 的两次恢复夹具失败、旧 `36d` 的 CLI／iOS OCR 未放行记录保留在历史章节，没有拼接为本轮通过。

| 身份 | 当前记录 |
| --- | --- |
| 发布源码 | [`bacd975bf169e89132ce263ba4550d85b84d3c7a`](https://github.com/xzcode/ex-agent/commit/bacd975bf169e89132ce263ba4550d85b84d3c7a)；包内身份与 tag 指向均已核对 |
| 同源码 CI | [run 50724316023](https://github.com/xzcode/ex-agent/actions/runs/50724316023)，attempt 1 |
| 启动时间 | 2026-12-21 11:54:17（Asia/Kuala_Lumpur） |
| 完整 CI 结论 | attempt 1，13 个 job 均 completed／success |
| 发行标记 | `v1.1.0-rc.3`；tag ref 精确指向 `bacd975bf169e89132ce263ba4550d85b84d3c7a` |
| 公开发行状态 | Release ID `490689758`；draft=false，prerelease=true；71 个名字唯一的附件均 uploaded，远端字节核验通过 |
| 实际发布时间 | 2026-12-21 12:09:24（Asia/Kuala_Lumpur）；API 原值 `2026-12-21T04:09:24Z` |
| 发行入口 | [v1.1.0-rc.3](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.3) |

范围见 [M42–M44 计划](M42-M44-PLAN.md)，使用见[客户端指南](CLIENTS.md)及[快速开始](CLIENT-QUICKSTART.md)。[M39–M41 验收](M39-M41-ACCEPTANCE.md)、[M31–M38 验收](M31-M38-ACCEPTANCE.md)与 M30 真实模型报告保持历史身份。[LIVE-ACCEPTANCE.json](LIVE-ACCEPTANCE.json) 仍为 pending，本批没有新增真实模型通过声明。

## 当前源码 verify：工程与 Web 已通过

[verify job 156523507551](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156523507551) 已success。完整日志62个test summary group合计 **235 Rust passed／0 failed／0 ignored**；Node **50 tests／50 pass／0 fail**；实际浏览器 **13条全passed**。12张当前PNG全部目视检查并按原字节归档。这些是bacd的本次结果，不沿用旧source。

| 检查 | 当前结果 | 范围 |
| --- | --- | --- |
| 工程门禁 | 已通过 | 格式、workspace、Clippy、架构、CLI PTY 与发行脚本回归 |
| Rust workspace | 235 passed／0 failed／0 ignored | 当前源码完整测试，包括继承的恢复 fixture |
| 前端状态与渲染 | 50 passed／0 failed | 当前轮、恢复、分组、路径／差异／分类／截断与路由 |
| 真实浏览器流程 | 13条全passed | 实际 Rust service、Worker、本机协议 fixture 和真实工具 |
| 原始 Web PNG | 12张目视与原字节归档通过 | 新来源、逐张目视与原字节归档 |

Web报告已确认source `bacd975bf169e89132ce263ba4550d85b84d3c7a`、version `1.1.0-rc.3`、dirty=false、real_service=true、browser_sandbox=true、live_provider=not_run。各平台重复测试和提交前预检不与verify计数累加。

| Web证据 | 本次已确认身份 |
| --- | --- |
| Web evidence artifact | [17405673373](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405673373) |
| Evidence ZIP | 889818字节；SHA-256 `65855f44ae368c59570b2d4cfa0bc03725d6a190683ea91b3721de69d1f843f3` |
| 原始报告SHA-256 | `e4534c821ea1d2e8b6af837b6a14c80bc8c5e4f69d045d84d1e22a5d68c8723e` |
| 原图归档 | 12张均已目视与原字节保存；[报告](screenshots/m42/web-report.json)／[清单](screenshots/m42/manifest.json)已为当前source和run |
| Web包artifact | [17405539048](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405539048)，artifact ZIP为967146字节；SHA-256 `3e91a5bf4b471ce8a47cc79feb6d3da376bbfca5b9909c884798b0feddc81882`；对应公开发行包已由 publisher 核对远端字节，artifact ZIP 与 Release 文件分别保留各自摘要 |

## 当前 bacd 的两项 CI 修正与既有恢复边界

当前提交修改 controller smoke 及两个 iOS Python 文件。controller smoke 保留 CLI `--version`、service `--help`、worker `--help`；通过 native Python `subprocess` argv 列表和 `shell=False` 传入字面 `/chain`，要求唯一真实运行报告，精确检查 completed／final_answer／“结果：600”、attempts／responses各3、tool_attempts／tool_successes各2及tool_failures为0。已用既存 Linux 成功输出与 Windows 回退输出验证同一解析函数接受／拒绝，当前Windows的实际600／两工具已由本次CI严格输出确认，五控制器均已通过该检查。

`mobile-ios-smoke.py` 将 OCR 单次调用的 `timeout=budget(30)` 改为 `timeout=budget()`，使用既有 **120 秒可见性检查总期限**的剩余时间；不续期、不减少四项判定或连续两帧，保留原始 PNG 和到期失败规则，Swift CPU 后端未改。`mobile-ios-smoke-test.py` 新增 3 项行为回归，覆盖慢 OCR、任一检查失败后重新累计两帧，以及第二次 OCR 不能延长总期限。本次实际 CI 中脚本测试 12／12、Swift 策略 7／7、真实 UI 测试 1／1、中英两语言各两连续帧、认证任务及包校验均通过。源码与实际 step 9 共同确认共享期限机制；没有记录 OCR 单次调用耗时，不能据此推断旧超时的驱动根因。

恢复 fixture 调整属于历史 `36d62cd`，由当前源码继承：checkpoint 前默认30秒，durable commit成功后对同owner／epoch真实renew为1秒并报告新expiry，保留current-thread park、实际kill／真实到期和10秒cooldown前置断言。生产租约、FenceIntent、权限与no-replay断言均未变。该修复已在36d Windows恢复suite14／14中通过，当前bacd也已在全部五个平台重新核对14个具体恢复用例及14／0／0 summary，未移用历史通过。

## 本批产品行为与当前验收

### M42：在输入区核对配置，创建后发送一次

本版把环境选择放在输入框上沿，Profile 放在底栏左侧，模型放在右侧。模型和环境浮层可搜索，显示真实连接、路径或 Worker 信息。首页“发送任务”先创建会话；确认结果后，认证身份、选择 epoch、草稿和目标会话仍匹配且为 idle／cleanup 已确认时才提交一次。已有会话的配置入口另建会话，保留原绑定与未发送草稿；顶部 New／Create 空会话路径保留。

当前源码 `draft-first-and-context` 已通过，范围为：真实 catalog 选项与搜索、一次创建／一次提交、取消或导航后的草稿，以及迟到创建不抢选择、不误发。原生单次 Create 等实际界面结果独立按平台记录。未知创建只读该会话 ID；未知任务提交保留原 request_id 查回执，不自动重放。 本 case 通过 fill／click 验证选择浮层的搜索；键盘自动验收覆盖命令面板和详情分隔条，没有据此声明选择浮层方向键导航已完成端到端测试。

本轮收口包括：提交／回执请求结束后刷新当前输入区，避免返回首页仍禁用；回执确认只清除同会话且仍等于原 prompt 的输入，避免切走再切回后恢复已消费草稿。其他文字与会话草稿继续保留。上述本轮行为已随当前源码的工程及真实浏览器验收通过，范围以逐项记录为准。

### M43：按真实环境组织会话，按需收起面板

分组身份来自完整 workspace 路径、Worker ID、通用或未知环境。同名目录采用足够的父路径供显示识别，不能据短名称合并；没有 Git 项目、分支或 worktree 的推断。置顶会话保留一个可见副本，搜索、筛选与数量面向已加载内容。单组折叠和统一折叠只改变显示。

桌面支持导航收起、临时专注和退出后恢复，以及拖动／键盘调节详情宽度。手机保留四个底部入口，Changes 归入 Results 区域。布局与折叠属于浏览器来源内偏好，不改变会话元数据、执行状态或权限，不承诺跨设备或动态桌面来源重启保存。

当前源码 `environment-group-navigation`、置顶／导航及手机／短屏原图已通过／目视核对：相同短目录名不混同、Workspace 与 Worker 不混同、搜索能命中 Worker、置顶不重复、父路径可辨、焦点及可滚动区域可用，折叠和面板调整没有新增任务请求。

### M44：当前运行的真实差异记录

Changes 与复制入口均从 `currentRunProjection(view, events).tools` 读取当前 session／run 的成功工具返回。receipt 后新的权威读取尚未到达时隐藏旧运行数据；当前身份缺失时采用既有保守投影，不推测 request 与 run 的关系。

| 显示类别 | 实际工具来源 | 证据含义 |
| --- | --- | --- |
| 已应用／applied | `file_write`、`file_patch` | 该次成功工具返回的写入差异；不保证文件之后未再变化 |
| 拟议／preview | `file_diff` | 现有文件与提议内容的比较；没有把提议内容写入文件 |
| Git 快照／snapshot | `git_diff` | 该次成功读取的差异，可能包括用户或其他进程修改 |

每次调用保留独立记录。同文件连续变化和多文件 Git 快照不合成为“任务造成的仓库净差异”，记录数量明确表示 Records。工具名、路径和差异按文本转义；失败、unknown、未完成或没有实际差异输出的卡片不成为有效变更记录。Git 需明确 executed、退出成功、未超时、未取消且截断标志有效。

精确增删行数只用于完整可解析的 unified diff；二进制、截断或不完整 hunk 保留未知。每条前端展示上限为 2000 行，复制仅包含工具实际返回的全部文本，不能补回工具已截断的部分。打开、折叠、展开和复制不运行 Git，不写文件、暂存、回退或提交。

当前源码 `current-run-changes` 已通过，已核对：通过确切批准实际写入文件后取得真实 `file_diff`，确认它标为拟议、原文件未被该预览改写，复制内容与工具返回一致，查看／复制期间不新增工具请求。既有 `current-run-results` 继续检查两轮隔离与迟到旧 GET；纯逻辑回归覆盖安全路径、缺字段、HTML 字符串、多文件 Git、截断与连续同文件调用。

## 当前 Web 流程与原图：13条通过、12图已归档

本次已通过13条流程：`login-and-host-boundaries`、`draft-first-and-context`、`create-run-and-transcript`、`two-device-session-sync`、`metadata-and-archive`、`exact-action-approval`、`lost-response-receipt`、`pinned-session-navigation`、`environment-group-navigation`、`current-run-results`、`current-run-changes`、`mobile-and-keyboard-layout`、`pagination-and-stale-modal`。以上13条在本次报告中均passed。

以下basename均来自run `50724316023`，12张原图已逐张目视检查并按原字节归档，[Web报告](screenshots/m42/web-report.json)与[截图清单](screenshots/m42/manifest.json)记录本次source／run及摘要。旧36d图保持原历史来源，没有换标。

| 画面 | 本次原图 basename | 已确认记录 |
| --- | --- | --- |
| 桌面首页 | `ex-agent-desktop-welcome-en-light.png` | 当前原图目视与原字节归档通过 |
| 输入区模型选择 | `ex-agent-desktop-inline-picker-en-light.png` | 当前原图目视与原字节归档通过 |
| 桌面确切审批 | `ex-agent-desktop-approval-en-light.png` | 当前原图目视与原字节归档通过 |
| 手机确切审批 | `ex-agent-mobile-approval-zh-light.png` | 当前原图目视与原字节归档通过 |
| 手机置顶 | `ex-agent-mobile-pinned-sessions-zh-light.png` | 当前原图目视与原字节归档通过 |
| 本轮结果 | `ex-agent-desktop-current-run-results-en-light.png` | 当前原图目视与原字节归档通过 |
| 本轮差异 | `ex-agent-desktop-changes-en-light.png` | 当前原图目视与原字节归档通过 |
| 桌面中文深色 | `ex-agent-desktop-conversation-zh-dark.png` | 当前原图目视与原字节归档通过 |
| 手机中文对话 | `ex-agent-mobile-conversation-zh-light.png` | 当前原图目视与原字节归档通过 |
| 手机会话列表 | `ex-agent-mobile-conversations-zh-light.png` | 当前原图目视与原字节归档通过 |
| 手机英文深色 | `ex-agent-mobile-conversation-en-dark.png` | 当前原图目视与原字节归档通过 |
| 短屏输入区 | `ex-agent-mobile-short-composer-en-dark.png` | 当前原图目视与原字节归档通过 |

任务、选择浮层、审批、分组和差异，以及手机／短屏发送控件、可见区域与滚动均已审阅。六张原生图以各自实际 job／artifact 和安装包身份另记，不混为 12 张 Web 原图。

## 当前原生、控制器与发布：全部通过

原生门禁核对安装身份、真实认证／创建／输入／发送、实际结果、回执／游标和确认清理。构建、控件存在或直接API成功不替代应用任务。 手机原生端到端范围是 HTTPS 登录、创建、发送、结果、回执和清理；确切审批与丢失响应由 Web 流程验证，持久重启恢复由 Runtime 测试验证。

| 原生目标 | 当前 job | 实际结果 | 证据 artifact | 包 artifact |
| --- | --- | --- | --- | --- |
| Linux x64 桌面 | [156523507863](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156523507863) | 真实原生任务600、179字节导出、回执／清理与包身份通过 | [17405688969](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405688969) | [17406480300](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17406480300) |
| Windows x64 桌面 | [156523507760](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156523507760) | 真实原生任务600、179字节导出、回执／清理与包身份通过 | [17406137371](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17406137371) | [17406082675](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17406082675) |
| macOS Apple Silicon 桌面 | [156523507868](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156523507868) | 真实原生任务600、179字节导出、回执／清理与包身份通过 | [17406590388](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17406590388) | [17405549810](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405549810) |
| macOS Intel 桌面 | [156523507864](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156523507864) | 真实原生任务 600、179 字节导出、回执／清理与包身份通过；DMG 两次创建后成功 | [17406667061](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17406667061) | [17405908507](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405908507) |
| Android Emulator | [156523507779](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156523507779) | 真实HTTPS UI600、回执／游标／清理及APK身份通过 | [17405208776](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405208776) | [17405149015](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405149015) |
| iOS Simulator | [156523507747](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156523507747) | 中英文各两帧、真实 HTTPS UI 600、回执／游标／清理及包身份通过 | [17405553412](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405553412) | [17405528764](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405528764) |

Android 已核对 rc.3／build 3 与完整 bacd 源码身份、实际原生 HTTPS 输入 `/chain` 及可见 600、receipt=true、cursor=32、cleanup=true、服务 exit 0 和 7／7 原生策略测试。evidence artifact SHA-256 为 `e8d9a8e7a543fd597c47284895978ef91addd45ca0cd8f6719fd4cb7b04cd1a8`，package artifact SHA-256 为 `641f974d4a5d5cd2321cf9e76aeaba3347902d93ea88572ef70b0eb62ad3a970`。该结果来自实际服务与 mock 模型，不代表物理设备或真实模型。

Linux x64、Windows x64、macOS Intel 与 Apple Silicon 四桌面分别通过 12 项实际原生检查：Cookie 会话、CSRF／Origin、真实控件、所选会话、可见结果、创建、执行、回执、事件游标、对话、真实导出及确认清理。安装包、owned service、浏览器会话均通过，shutdown=confirmed；任务使用实际服务／工具与 mock 模型。四份导出均独立验证为 179 字节，SHA-256 `ab7db7e9d51e5e30ca2650264907b7235e4f8a6907bc86f77ff4c13f04c66499`；Linux 目录来源为 home-default，Windows 与两种 Mac 为 configured。原图均已审阅并归档，没有用保存提示代替真实文件验证。

两种 macOS DMG 的安装、校验和代码封印均通过，Gatekeeper 均为 `rejected_unsigned_preview`。Intel 在同一 job 内创建 DMG **两次**：首次 `hdiutil create` 报告 `Resource busy`；第二次使用独立输出路径成功，随后安装及任务验收通过。这是同一次 run attempt 1 内的构建步骤尝试，不是整轮或整 job 重跑。Intel evidence artifact 为 207063 字节、SHA-256 `2b32616dd9028e0f9d74d6361747b13d9575b936b13562af5b52a934e93e0340`；package artifact 为 12506292 字节、SHA-256 `a42bdd861b70c0ba5f18a546b6927af785afc27c3030687f405595f3d9763994`。四桌面 production signing 均为 NOT_CONFIGURED；macOS 未公证，未完成商店发行，也未扩大 macOS／Windows 的本机受限执行能力。

iOS 实际脚本测试为 12／12，Swift 策略为 7／7，认证 UI 测试为 1／1（50.844 秒）。英文和简体中文均取得两张连续原图，每帧 brandTitle、localizedCTA、pageTitle、systemBannerClear 四项均为 true。真实 HTTPS 界面完成 `/chain → 600`，receipt=true、cursor=32、cleanup=true、服务 exit 0；最终 1206×2622 原图完整显示任务和结果，没有键盘或选择菜单遮挡。evidence artifact 为 1613943 字节，SHA-256 `667aa1dabc6ef0d4682c1033368f16cdabc8869d3282ebfd280c943f99579065`；package artifact 为 1601578 字节，SHA-256 `ef37276e6e67fb470dfb809abd5d8aa19569fd44958b02ec531d2dd014226dd0`。

iOS 的 Simulator 和 device 包 Info.plist 均为 CFBundleShortVersionString=`1.1.0`、CFBundleVersion=`3`、EXReleaseVersion=`1.1.0-rc.3`、EXBuildRevision=`bacd975bf169e89132ce263ba4550d85b84d3c7a`。实测安装与包内 Simulator executable 的 SHA-256 均为 `f64dc271b68073d6a58eae7b5f100cc45e84e7814ef56ae3f3f922747e34d21b`；artifact 及内外 manifest 摘要均匹配。两手机沿平台默认 TLS 信任，临时 CA 仅安装到受控 Emulator／Simulator；应用信任配置未放宽。iOS device archive 未签名，不是可安装的签名 IPA，也不是 TestFlight 发布。

### 六张原生任务原图

全部 18 张图已由平台审计与主审阅逐张检查，并按原字节归档。以下六张原生图与上方 12 张 Web 图均来自 bacd／run 50724316023／attempt 1。[截图清单](screenshots/m42/manifest.json) SHA-256 为 `24dfc7983b9ea901b158ffb5a42eaa97f6f4582d7fa24326d7abcc891e43f07f`；其中 source、job、artifact、尺寸、字节数及逐图摘要完整保留。

| 原生目标 | 原图 | 字节数 | SHA-256 |
| --- | --- | --- | --- |
| Linux x64 | [ex-agent-linux-x64-native-workspace.png](screenshots/m42/ex-agent-linux-x64-native-workspace.png) | 66028 | `eb0bbdf05858002cbfb6c353eaa743ad2f9d5e4d698344874b625f47124bca22` |
| Windows x64 | [ex-agent-windows-x64-native-workspace.png](screenshots/m42/ex-agent-windows-x64-native-workspace.png) | 55553 | `dfecb34c2d3dc36816d72fe15d1d90aeda65b7d566c05503718b0cb1c44090a8` |
| macOS Intel | [ex-agent-macos-intel-native-workspace.png](screenshots/m42/ex-agent-macos-intel-native-workspace.png) | 228263 | `a04eeb02c9dd4196e4b4a4475b213cbaa3e3c9adb8bf89c540bb6483826b5cd4` |
| macOS Apple Silicon | [ex-agent-macos-arm64-native-workspace.png](screenshots/m42/ex-agent-macos-arm64-native-workspace.png) | 140600 | `709949da8d99391ce1234dec30846eaa19e4c5de7b5c4f4543bd32477fbe1412` |
| Android | [ex-agent-android-native-task.png](screenshots/m42/ex-agent-android-native-task.png) | 148609 | `a2c1f70fdeef8c8c45f1513d3c0eea67f4fe48525b4c43e70daa13abb5d268a3` |
| iOS | [ex-agent-ios-native-task.png](screenshots/m42/ex-agent-ios-native-task.png) | 196128 | `d24721628daef86de7387c10bec39a29d09187d26e3c07b6f631651de8ead2c7` |

### 五控制器实际任务

| 控制器目标 | 当前 job | 实际结果 |
| --- | --- | --- |
| Linux x86_64 | [156524578534](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156524578534) | 已通过：portable73／0，恢复14／14；严格字面/chain600／两工具，打包上传成功 |
| Linux ARM64 | [156524632603](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156524632603) | 已通过：portable73／0，恢复14／14，执行门禁26／0；严格字面/chain600／两工具，打包上传成功 |
| macOS Intel | [156524578471](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156524578471) | 已通过：portable73／0，恢复14／14；严格字面/chain600／两工具，打包上传成功 |
| macOS Apple Silicon | [156524615325](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156524615325) | 已通过：portable73／0，恢复14／14；严格字面/chain600／两工具，打包上传成功 |
| Windows x64 | [156524578519](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156524578519) | 已通过：portable71／0，恢复14／14；严格字面/chain600／两工具，打包上传成功 |

### 五控制器CI包身份

以下全部绑定当前bacd／rc.3／run50724316023／attempt1，实际版本输出为EX Agent1.1.0-rc.3（API v1；Worker v1）。每个恢复suite的14个具体测试名及实际14／0／0 summary均已核对；portable计数不与verify235项相加。CLI --version、service --help、worker --help均使用原flag通过。下列是 CI 打包与上传证据；对应公开 Release 文件随后也通过 publisher 的远端字节核验。

| 控制器target | CI artifact | archive字节数 | archive SHA-256 |
| --- | --- | --- | --- |
| `x86_64-unknown-linux-gnu` | [17406131247](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17406131247) | 26197113 | `2ee278d6bee7740a5e3c3c812eb00725314c24ee2a56049b29a586a80aa270f0` |
| `aarch64-unknown-linux-gnu` | [17405778297](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405778297) | 25212965 | `01617d17ef54c98ff4a9d32749477d3f3cdd28d699efa69115fcab5b66748acf` |
| `x86_64-apple-darwin` | [17405609780](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405609780) | 20831225 | `055eb27b667d97659b0e7e55a2faac76925ad04ea98a9b4ef2cdd738e1c0e5ec` |
| `aarch64-apple-darwin` | [17405599488](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17405599488) | 19635490 | `6ea39f60cbc897382fff85fa7a5012e658b8c4c3f72d0058d09d517b0a16392d` |
| `x86_64-pc-windows-msvc` | [17406355666](https://github.com/xzcode/ex-agent/actions/runs/50724316023/artifacts/17406355666) | 19431490 | `584483e71abfca7c9149b2d141450de2d2ecaa15ad2f1490835b0ab3a78fe384` |

每个平台均记录当前 source、实际 rc.3 版本、portable 计数、严格 CLI 运行报告、包校验和上传，没有只按绿色 job 放行。macOS／Windows 受限工作区执行仍使用已配置 Linux Worker，Linux 本地仍需内核隔离；跨平台打包不扩大权限。

### 公开发布

| 发布项目 | 实际结果 | 已核对证据 |
| --- | --- | --- |
| Web 发行包 | 已通过 | CI 包 artifact 身份、静态资源版本／source／清单及对应公开文件远端字节 |
| 聚合发布 | `published_verified_release` | [publisher job 156528723530](https://github.com/xzcode/ex-agent/actions/runs/50724316023/job/156528723530)；run attempt 1 的 13 个 job 全部 success |
| 发行标记 | 已通过 | `v1.1.0-rc.3` 的 Git ref 精确指向 `bacd975bf169e89132ce263ba4550d85b84d3c7a` |
| Release 元数据 | 已公开的预发布 | ID `490689758`；draft=false；prerelease=true；2026-12-21 12:09:24（Asia/Kuala_Lumpur） |
| 公开附件 | 71 个，全部验证通过 | 名字唯一、全部 uploaded；确切集合、发行清单、远端字节和逐文件摘要匹配 |

publisher 的唯一实际结果为 `published_verified_release`，tag=`v1.1.0-rc.3`，commit=`bacd975bf169e89132ce263ba4550d85b84d3c7a`，verified_assets=71；Release API、tag ref、最终 jobs 快照与发布日志相互一致。公开预发布完成的是本次 RC 范围，物理设备、生产签名、公证、TestFlight 及商店发行仍分别记录。

## 历史36d：Windows恢复通过，但CLI工具链检查有缺口

历史 `36d62cd` 的 Windows controller job `156517427281` 为 success；portable **71 passed／0 failed**，其中 runtime recovery **14／14**，两个历史失败用例及冷却恢复用例均通过。版本输出为 `EX Agent 1.1.0-rc.3 (API v1; Worker v1)`，同源码打包与上传也成功。但实际 `Run report` 的 final_answer 是 mock 默认帮助文本，`attempts=1`、`responses=1`、`tool_attempts=0`、`tool_successes=0`，不能记为 `/chain → 600` 成功。

该 step 明确使用 Windows Git Bash 调用 native CLI，并传入 `/chain`；MockProvider 只有精确匹配该字面量时才执行链任务。现象与 [MSYS2 官方记录的参数路径转换](https://www.msys2.org/docs/filesystem-paths/#automatic-unix-windows-path-conversion)机制一致，但该日志没有记录实际收到的 argv，不能把转换后的路径当作现场实测。该源码四个 Unix 控制器实际报告均为最终 600、三次响应和两次工具成功，分别保留自身来源。

历史 `36d` 未发布，且未再重试。该缺口的测试补强已纳入当前 `bacd`，只修改控制器 smoke 步：原 CLI `--version`、service `--help`、worker `--help` 保留；Python 以 argv 列表和 `shell=False` 传递字面 `/chain`，仅接受唯一真实报告，严格检查 completed／final_answer、精确“结果：600”、三次 attempts／responses、两次 tool_attempts／tool_successes 及零 tool_failures。已用保存的 Linux 成功输出和 Windows 回退输出验证同一解析函数分别接受／拒绝；该解析器检查本身不作为新Windows任务通过；随后当前`bacd`已在五控制器上独立完成实际严格链验证，包含Windows的600与两工具结果。

该源码 [run50722039369](https://github.com/xzcode/ex-agent/actions/runs/50722039369) 的verify确有235 Rust／50 JS／13 browser通过及12张Web原图完成目视归档。Web artifact17405101112为889112字节，SHA-256 `6b43e7a806e6ac7f8feae83f190ae6ae7f935b35a497b5eb30abae95822b322d`；报告SHA-256 `4688cbdec2b8ab2fdb32effc3761ec2bb39d39eebc48eed5bae1cb7239482c42`。这些成功只属于36d，不能计为当前bacd结果。

## 历史36d：iOS中文OCR进程超时，认证任务与包校验未运行

[iOS job156516301154](https://github.com/xzcode/ex-agent/actions/runs/50722039369/job/156516301154) 第9步 `Install and inspect real iPhone simulator views` 在中文 `frames-zh-Hans/frame-001.png` 的visibility-check进程调用中，于30秒后抛出TimeoutExpired，尚未返回OCR判定。英文两帧和7项原生策略测试通过；中文连接页原图已人工检查且完整可见，没有系统弹窗遮挡，但人工目视不代替OCR门禁。后续认证原生任务、package identity及已安装／包内executable比较均为 **NOT_RUN**。

失败时间为2026-12-21 11:43:39（Asia/Kuala_Lumpur），伴随 `IOServiceMatchingfailed for: AppleM2ScalerParavirtDriver` 输出；根因未确定，不能推导为应用崩溃或已确证驱动故障。[失败证据artifact17405232377](https://github.com/xzcode/ex-agent/actions/runs/50722039369/artifacts/17405232377) 为716317字节，SHA-256 `86ceaad6f52a5fc81c620338947d61ef3154994b0353fcb3f58f725a865478c8`。此失败与同源Windows已通过的恢复测试、未完成的CLI链验证分开记录。36d 未发布；随后当前 bacd 按既有总预算完成了中英文可见性门禁、认证任务及包校验，结果和新原图见上方原生记录，没有借用旧图。

## 历史82ea：两次Windows恢复夹具失败

[Windows controller job 156506013123](https://github.com/xzcode/ex-agent/actions/runs/50718380219/job/156506013123) 在第 6 步 `Verify portable core, SDK scheduling and storage` 失败，尚未完成该平台的接口 smoke 和打包。失败测试为 `agent-store-sqlite/tests/runtime_recovery.rs` 中的 `complete_response_survives_kill_and_resume_consumes_it_without_another_request`；本 suite 为 13 passed／1 failed／0 ignored，退出码 1。

子进程 `crash_runtime_worker` 在第 434 行报告 `Failed Provider: session storage: LeaseLost: session lease is absent, expired, or superseded`，父测试第 452 行报告 `worker exited before returned checkpoint`。因此本次未到达“kill 后恢复已返回模型结果且不新增模型／工具请求”的断言，不能记为恢复测试通过。

已将 rc.2 被测源码 `e7f1ee105498ba4d98b4d7fc291a057a0fb8b886` 与旧候选 `82ea7f9abe3cafbb9f3946d4780192bcbc32db22` 的相关文件逐一对比，Git blob 完全相同：

| 文件 | 两版相同的 Git blob |
| --- | --- |
| `crates/agent-store-sqlite/tests/runtime_recovery.rs` | `ea87c367e79b88b30f4c27d91c8cf79f91ef7f25` |
| `crates/agent-store-sqlite/src/lib.rs` | `0723879292f2b55b86332fc485fd96ae75f9c64e` |
| `crates/agent-core/src/runtime.rs` | `ba38af2fa4e0a92be0d40481f942b41dfbc59fd4` |

fixture 第 403 行将租约固定为 **1 秒**，生产默认 `RuntimeConfig` 为 **30 秒**。该子进程使用默认单线程 Tokio 测试运行时；heartbeat 通过 `tokio::spawn` 在 TTL／3 后续租，而 fixture provider 的 future 可立即完成，中间有多次同步 SQLite 提交。suite 开始至子进程报错约 1.281 秒，与短租约在调度／I/O 压力下到期相符，但日志没有逐次 acquire／renew／commit 时间，无法精确拆分 CPU、调度与 I/O 耗时，不能据此认定为已确证的一次性 runner 故障。

测试数据库按父进程 PID 与原子计数隔离；returned 分支没有释放或替换 owner，未发现跨测试状态串扰。SQLite 对 owner、epoch 和真实 expiry 的严格检查保持失败关闭，符合现有约束。原测试仍要求先落盘边界、实际 kill 子进程、等待真实 expiry 后恢复。

首轮 run 已 completed／failure，完整 13-job 快照保留。2026-12-21 11:23:32（Asia/Kuala_Lumpur）对 Windows 失败 job 发起唯一一次原源码重试；[attempt 2 job 156512454471](https://github.com/xzcode/ex-agent/actions/runs/50718380219/job/156512454471) 的 release 构建通过，但第 6 步 portable 测试仍失败，接口 smoke、打包与上传均跳过。本次失败用例为 `nonretryable_model_failure_survives_kill_without_another_request`，suite 仍为 13 passed／1 failed／0 ignored。2026-12-21 11:28:05.999（Asia/Kuala_Lumpur）子进程再次于第 434 行因 `LeaseLost` 在 durable checkpoint 前退出，父测试第 452 行报告 `worker exited before failed_nonretryable checkpoint`；首轮失败的 returned 用例在本次通过。

两次失败发生在不同检查点用例，共同使用 1 秒 fixture 租约；这支持短租约时序敏感性的判断，但日志仍不足以拆分 CPU、调度与 I/O 耗时，也不能声称已确证一次性 runner 故障。其他成功 job 在 attempt 2 仅沿用原结果，并未重新执行。旧源码没有修改生产租约、测试选择或断言；不再重跑该失败候选。测试专用修复随后进入 `36d62cd`，并在该源码 Windows 的恢复 suite 14／14 中通过：检查点前沿用默认 30 秒租约，提交成功后对同 owner／epoch 实际续租为 1 秒并报告返回的真实 expiry，保留单线程 park、实际 kill 和真实到期等待；retry cooldown 调整为 10 秒并增加恢复前仍在 deadline 之前的断言。该恢复验证不覆盖 `36d` 另列的 CLI／OCR 问题；当前 `bacd` 随后使用自己的完整 CI 完成全部门禁，其通过结论、截图及包身份与这段历史分开记录。

旧候选 run `50718380219` 曾通过 verify（235 Rust／50 JS／13 browser／12 Web PNG）、六个原生目标和四控制器。这些结果仅属于旧源码；Web artifact `17402922731`、archive SHA-256 `f310a980b218d036456b2bbb00eb02a8768d9475361978640d0f08cde4a2711c` 及原六张原生图保留原身份。旧控制器审计、两次失败日志与原始 artifact 独立保留，不将原图改标为当前源码，也不拼接新候选结果。

## 更早8d44：布局等待失败（历史记录）

旧候选源码 [`8d44f49644133311a07912ff99d69b1382185605`](https://github.com/xzcode/ex-agent/commit/8d44f49644133311a07912ff99d69b1382185605) 的 [CI run 50717711859](https://github.com/xzcode/ex-agent/actions/runs/50717711859) 在 verify 的 `current-run-changes` 最后布局检查失败：服务 API 已报告任务完成，但界面尚显示 Stop；布局 helper 直接取得此时不存在的 Send 控件，得到空节点。

修复仅调整测试等待：先确认当前会话的界面进入与服务一致的终态，并恢复 Send 控件，再执行相同的 viewport 布局断言。应用代码未因此修改，原有断言和门槛未减少。首尔工作树在修复后再次运行 13 条浏览器流程／12 张 PNG，退出码为 0；这属于开发重验，不能替代新候选的完整 CI。

后续候选 `82ea7f9abe3cafbb9f3946d4780192bcbc32db22` 使用 run `50718380219` 重新运行全部门禁。旧 run 的失败及各平台记录保留原身份，不把旧平台结果计为新源码通过，也不将测试等待修复推导为当前整轮已通过。

## 开发预检记录（不替代当前CI）

前端纯逻辑预检已记录 **50 项通过**。浏览器预检报告记录版本 `1.1.0-rc.3`、`result=passed`、13 条流程通过和 12 张 PNG；其 Git 基线为 `68ca50ee6f7a66407f85b6b577d4d4f08ad8e524`，明确 `dirty=true`。报告中的服务和浏览器沙箱均为实际启用，`live_provider=not_run`。

这份工作树预检不绑定最终发布提交，不是上方同源码 verify 的结论。它的截图没有用作 rc.3 最终发行图，测试数量也不与最终 CI 累加。最终平台、发布及附件结论全部来自 run 50724316023 的实际证据。

## 恢复、权限与交付边界

任务阶段和用量仍来自服务状态、本轮事件及匹配报告；清理未确认不能宣布完成，缺失用量不补零。receipt 确认继续作废旧同步 token，未知提交只查原回执。当前轮报告、工具与差异不借用前一轮，历史对话仍按已加载范围展示。

Profile、模型和环境选项仅来自宿主允许的 catalog。浏览器不能写模型凭据或任意宿主文件；本批没有 reasoning effort、自动审批、分支／worktree 或附件上传 API。确切审批、来源／CSRF、工作区与 Worker 边界、未知副作用不重试、连续重启的 unknown 身份均保留原约束。

当前真实模型验收仍为 pending，历史 v1.0.0 模型报告不用于放行本次稳定版。Android 使用开发签名；iOS 提供 Simulator 应用和未签名设备 archive，签名真机／TestFlight 未由 Simulator 验收替代；macOS 未由本批宣称 Developer ID 公证。生产签名、物理设备和商店发行保持独立记录。

## 收尾结论与证据归属

最终发布来源为 `bacd975bf169e89132ce263ba4550d85b84d3c7a`／run `50724316023`、attempt 1，13 个 job 全部成功。安装包、报告、18 张原图和 tag 的身份均核对一致；公开预发布于 2026-12-21 12:09:24（Asia/Kuala_Lumpur）完成，71 个公开附件通过远端字节核验。截图保留实际采集源码，后续仅文档归档的提交不改变其被测身份。

M42–M44 的 RC 交付已完成。历史 82ea／36d 的失败和局部成功保持各自来源，不作为本轮证据；Intel DMG 的两次创建尝试也完整记录。真实模型、生产签名、物理设备及商店发行继续按独立结果记录。