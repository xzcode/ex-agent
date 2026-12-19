# M31–M38 验收与交接

记录日期：2026-12-20（Asia/Shanghai）。开发版本：`1.1.0-rc.1`。原始基线为 `2b99e12fd600ef2fe0ebc649a870960b639a6217`，合并并行提交 `507e6e580575904516e5f173ad41ecfd6765cd13` 的对话顺序修复与加强的发行检查；本地结果属于该基线上的本轮工作树，不能写成已经发布的同提交验收。最终发布身份由 CI 生成的 commit、manifest 和 Release tag 共同确定。

## 已执行的本地预检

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
- `apps/web` 是独立工作台，使用宿主 catalog、持久事件与回执。网络异常不导致自动重发；旧历史请求和旧弹窗不能改变新的交互。
- `apps/desktop` 捆绑同源码服务和界面；`apps/mobile` 提供独立 Android／iOS 原生连接与生命周期。EX Pilot 的可复用源码保留 Apache-2.0 原始法律文件，无运行依赖。
- 生成的包携带 EX Agent 独立图标、准确版本、来源、依赖法律文件和能力边界。

## 尚需独立外部条件的结果

当前 `docs/LIVE-ACCEPTANCE.json` 为 pending。历史 M30 的真实模型通过绑定历史源码，不为新候选版放行。Android 生产签名、Apple 设备签名／TestFlight、macOS Developer ID 公证、物理手机和应用商店发行仍分别记录，不由模拟器或编译结果推断。

本轮提供开发候选产物和确切的多平台验收流水线。最终成功的构建／原生任务／发行链接应按对应提交的 [Actions](https://github.com/xzcode/ex-agent/actions/workflows/engine.yml) 与 [Release](https://github.com/xzcode/ex-agent/releases) 核对。使用说明见 [CLIENTS.md](CLIENTS.md)。
