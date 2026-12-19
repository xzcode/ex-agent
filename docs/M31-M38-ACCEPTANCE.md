# M31–M38 验收与交接

记录日期：2026-12-20（Asia/Shanghai）。EX Agent **1.1.0-rc.1** 的 M31–M38 开发候选范围已完成验收并公开发布。安装包与验收报告共同绑定源码 [`5849e7fd11ce7db007b87413b576a47227338501`](https://github.com/xzcode/ex-agent/commit/5849e7fd11ce7db007b87413b576a47227338501)；工程及原生任务见 [CI run 50530176544](https://github.com/xzcode/ex-agent/actions/runs/50530176544)，下载、原始截图与校验和见 [本次 RC Release](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.1)。后续纯文档提交不改变这些二进制的发布源码身份。

首次安装、模型配置和 Web／手机宿主设置见 [快速开始](CLIENT-QUICKSTART.md)。控制器压缩包包含该指南；原生安装器用户可使用在线指南，不据此声明每个原生安装包均内置文档。

## 发布源码的最终验收

| 检查 | 实际结果 | 证据范围 |
| --- | --- | --- |
| Rust workspace 测试 | 232 通过，0 失败，0 忽略 | 50530176544 的实际完整日志；工程格式、编译、Clippy、架构和 CLI 门禁同时通过 |
| Web 状态与渲染测试 | 21 通过，0 失败 | 同一源码的既有 Web 单元测试 |
| 真实浏览器流程 | 8 条全部通过 | 干净源码、实际 EX Agent 服务、两个浏览器上下文、确切文件审批、回执与手机／键盘交互 |
| Web 原始截图 | 9 张 PNG | 正常 Chromium sandbox；原始字节、尺寸、摘要和源码身份由报告及发行清单核验 |
| 原生包装与验收契约 | 11 通过 | 原生边界、证据身份、实际导出和移动任务契约；不代替下列已安装应用的实际任务 |
| 控制器压缩包 | 5 个目标通过并发布 | Linux x86_64／ARM64、macOS Intel／Apple Silicon、Windows x64；包与 manifest 绑定 5849e7fd11ce7db007b87413b576a47227338501 |
| 桌面应用 | 4 个目标安装、认证任务、关闭清理与实际 Markdown 导出通过 | Windows x64、macOS Intel／Apple Silicon、Linux x86_64；导出内容、字节数及摘要实际核对 |
| Android | debug APK 与 Emulator 认证任务通过 | 已安装应用的原生控件操作、完成状态、可访问结果文本、原请求回执及原图；不是物理手机或商店验收 |
| iOS | Simulator 认证任务通过；未签名设备 archive 构建通过 | 原生控件完成创建与任务链路；Simulator 包和设备归档分别核验，不提供已签名 IPA 或 TestFlight |
| RC 发布 | 同源码门禁、完整附件、公开 Release 与远端摘要复核通过 | 发布 tag 指向 5849e7fd11ce7db007b87413b576a47227338501；发布清单、原始截图及逐文件校验和见本次 Release |

上述结果由最终源码的 CI、产物清单与实际公开 Release 共同确认。需要重跑的任务按 50530176544 的最终 job／attempt 记录核对；不把旧源码或单平台诊断分支的结果拼成同提交全平台通过。模型使用内置 mock 或本机协议 fixture，服务、Runtime、工具、审批和文件产物实际执行；当前源码的真实模型验收仍为 `pending`。

iOS 在本次 CI 的第一次尝试中出现 `simctl launch` 120 秒及 `simctl shutdown` 45 秒超时，尚未产生截图或执行 OCR／任务。保持源码不变后，第二次尝试的 [iOS job 155918700799](https://github.com/xzcode/ex-agent/actions/runs/50530176544/job/155918700799) 完成了全部原生验收。其余平台保留同一源码的已通过结果，发布器最终重新下载并核验全部 **65 个公开附件**。

## 历史本地预检

以下保留发布前工作树的本地记录：原始基线 `2b99e12fd600ef2fe0ebc649a870960b639a6217`，合并并行提交 `507e6e580575904516e5f173ad41ecfd6765cd13` 的对话顺序修复与发行检查。它们不替代上面的最终源码验收；各项数量保留原记录，原生包装的最终 11 项结果另列于上表。

| 检查 | 实际结果 | 范围 |
|---|---|---|
| 架构边界 | 通过 | 20 个引擎 crate；Core 隔离、共享 Host；10 课继续独立 |
| Rust fmt / check / clippy | 通过 | 根 workspace，全 targets Clippy，warnings 作为错误 |
| Rust workspace 测试 | 232 通过，0 失败，0 忽略 | 实际文件、进程隔离、SQLite、Worker、模型协议 fixture、API 与浏览器会话 |
| CLI PTY 回归 | 通过 | 实际交互、脚本兼容、完整审批指纹、错误批准拒绝及真实文件写入 |
| Web 状态与渲染测试 | 21 通过 | 不确定回执、保留字会话 ID、翻译、Markdown 与文本转义 |
| 真实浏览器流程 | 8 条通过 | 实际 EX Agent 服务、两个独立浏览器上下文、文件审批、断线回执、手机布局与并发 UI |
| 发行控制器及版本门禁 | 8 通过 | 五目标 archive、版本与 HEAD、历史证据隔离、远端附件校验 |
| 客户端发行门禁 | 15 通过 | 缺平台、原生任务或桌面导出未执行、源码不符、hash、ZIP 路径与成员、公开清单字段 |
| 原生包装契约 | 7 通过 | 原生边界、导出完成证据、真实 Markdown 字节与失败结果拒绝 |
| Web PNG 发行检查 | 2 通过 | 实际 PNG 字节原样打包及伪 PNG 拒绝 |
| 当前真实模型验收门禁逻辑 | 1 通过 | 验证器本身的回归；不代表真实模型已调用 |

浏览器采用 Chromium 的正常 sandbox；本地服务器补齐系统渲染依赖及中文字库后取得原始 PNG。截图保持真实页面字节，未使用设计稿或图像生成替代。模型为内置 mock 或本机 Chat Completions fixture，运行和文件写入由真实 Runtime 执行。

## 同提交发行门槛

`.github/workflows/engine.yml` 在干净 checkout 重跑工程与浏览器门禁，调用 `clients-native.yml` 构建及安装独立 native apps。以下任一条件不成立都会停止发行：

1. Web 报告必须绑定当前 commit 和版本，`dirty=false`、`real_service=true`，全部必需流程通过；截图摘要、尺寸和真实 PNG 头一致。
2. 五个 controller target 的压缩包及逐文件 manifest 必须匹配当前执行源码和目标。
3. 四个桌面 target、Android、iOS、Web 共七个 client artifact 必须齐全；每个原生客户端的 `authenticated_native_task` 必须为 `passed`。桌面还必须实际点击导出，完成原生下载并核对 Markdown 内容、字节数和摘要，`conversation_export` 为 `passed` 后才可发布。
4. Android 发行 ZIP 包含 APK；iOS 同时包含 Simulator 和设备 archive。嵌套清单覆盖所有文件，保留原始 LICENSE／NOTICE，拒绝不明路径、符号链接与摘要变化。
5. 本地版本必须存在于目标 Git commit，HEAD 必须等于发布 commit。发布 tag 不覆盖，已存在的附件要下载并逐字节复核。

桌面任务应通过实际工作台控件完成，手机任务通过原生 UI 自动化完成。API 直接成功、启动页出现或脚本存在，均不能代替这个门槛。所有测试 fixture 的口令、私有状态和 CA 私钥仅留在私有临时目录，不进入上传白名单；公开报告只记录必要状态。

## 主要变更与兼容边界

- `agent-sdk` 添加不占用所有 Runtime 的会话索引、持久请求回执，以及 revision 保护的名称／归档元数据。归档不等于取消；原任务和日志保持原语义。
- `agent-service` 添加明确来源的浏览器会话、HttpOnly Cookie、CSRF、固定静态资源白名单，以及桌面一次性引导；既有 Bearer `/v1` 接口保留。
- `apps/web` 是独立工作台，使用宿主 catalog、持久事件与回执。网络异常不导致自动重发；旧历史请求和旧弹窗不能改变新的交互。消息容器提供有序日志语义；新建对话框的初始焦点不会自动打开模型选择器。
- `apps/desktop` 捆绑同源码服务和界面；`apps/mobile` 提供独立 Android／iOS 原生连接与生命周期。EX Pilot 的可复用源码保留 Apache-2.0 原始法律文件，无运行依赖。
- 生成的包携带 EX Agent 独立图标、准确版本、来源、依赖法律文件和能力边界。
- Web、Android 和 iOS 连接同一个已配置的 HTTPS 服务时共享该服务的会话和持久事件。桌面应用自带独立的本机 loopback 服务和私有状态；该动态地址不是手机宿主地址，不同独立服务之间不会自动合并数据。
- Windows／macOS 的工作区与进程任务使用已配置的 Linux Worker；Linux 本地执行仍须满足实际隔离能力。手机任务留在所连服务或 Worker，不声明手机本地沙箱。

## 尚需独立外部条件的结果

当前 [LIVE-ACCEPTANCE.json](LIVE-ACCEPTANCE.json) 为 `pending`。历史 M30 的真实模型通过绑定历史源码，不为当前源码的稳定版放行。本次 Android 为 debug 签名 APK；iOS 为 Simulator 应用和未签名设备 archive；macOS 包尚未完成 Developer ID 公证。Apple 设备签名／TestFlight、Android 生产签名、物理手机验证与应用商店发行未由本次 RC 完成，各自状态以产物清单明确记录。

本记录的完成状态限定为 M31–M38 的开发候选交付；稳定版仍执行 [发布门禁](RELEASE.md)。使用者可从 [本次 RC](https://github.com/xzcode/ex-agent/releases/tag/v1.1.0-rc.1) 选择对应系统的安装包，按 [快速开始](CLIENT-QUICKSTART.md) 完成首次运行及模型／远程宿主配置；日常操作与导出行为见 [CLIENTS.md](CLIENTS.md)。
