# M39–M41：任务入口、任务导航与本轮结果

记录日期：2026-12-21（Asia/Shanghai）。基线 `a25531d0ec95098bbbda8ecd0968a0ebca59984e`；开发版本 `1.1.0-rc.2`。上一候选版的独立客户端交付见 [M31–M38 验收](M31-M38-ACCEPTANCE.md)。本批实现和验收正在进行，完成状态以本批实际记录及同源码 CI 为准。

用户要求继续参考竞品改善日常使用体验。本批聚焦已经存在的模型、环境、会话、事件和审批能力，让开始任务、切换任务、理解进度和查看本轮结果更直接。

## 范围与验收门槛

| 阶段 | 产品变化 | 必需证据 |
| --- | --- | --- |
| M39 | 首页先写任务，再确认模型／Profile／真实工作区或 Worker；明确创建并发送；沿用当前或最近成功的环境，保留草稿 | 真实服务中创建与发送各一次；取消或切走不误发；实际 Worker 和工作区选择沿用；原生空会话创建兼容 |
| M40 | 常用会话置顶、已加载范围的状态计数、状态快捷入口；审批、活动、结果各有去向 | 两客户端、置顶／取消置顶、归档及搜索、过期审批作用域；桌面、手机和短屏实际布局 |
| M41 | 服务提供明确的当前 run_id，启动新轮清旧报告；本轮进度、工具摘要和结果按同一身份显示；技术信息收进详情 | 连续两轮无旧报告泄漏、加载／未加载会话索引与重启一致；admission 到 checkpoint 间连续重启保持 unknown；真实浏览器保留完整历史并仅显示本轮结果 |

本批不把任务管理偏好写入权限或会话元数据。置顶等展示偏好按当前浏览器来源保存；已配置固定 HTTPS 宿主可在同一浏览器来源中沿用，其他浏览器和其他设备不共享。桌面服务使用动态 loopback 端口，因此不承诺这些浏览器偏好跨桌面重启保存。模型、Profile 和环境仍须通过宿主 catalog 校验。

## 身份与恢复约束

`SessionView.run_id` 为可缺省反序列化的数字或 null，来自持久 admission 的 expected run identity；它不等于字符串 `request_id`。新任务排入运行时就清空旧报告，报告必须同时匹配 session 和 run 才能展示。索引、轮询、恢复和 UI 使用同一身份；读取旧服务缺字段时采用保守兼容路径，不将历史工具自动归入当前任务。

一次提交已经受理但还没持久化 Runtime checkpoint 时，连续重启也必须保留 unknown 和未确认清理，不能逐次退回 idle。未知请求继续读取原始回执，不重放任务。手机、Web、桌面保留既有精确审批、CSRF、过期弹窗与异步请求作用域检查。

任务阶段来自真实事件和服务状态，使用“请求模型、执行工具、等待审批、等待同步”等可解释文本，不猜测完成百分比。连接状态与执行状态分别呈现。

## 竞品依据

参考的是公开说明中可核实的日常操作。EX Agent 的功能以自身实际实现为准。

- [Codex / ChatGPT projects and chats](https://learn.chatgpt.com/docs/projects)：固定常用会话、查找和归档，以及项目上下文。
- [Codex on mobile](https://learn.chatgpt.com/docs/mobile)：从手机选择执行上下文、查看进度、审批和结果。
- [命令与快捷键](https://learn.chatgpt.com/docs/reference/commands)：快速查找与任务导航。
- [WorkBuddy 任务管理](https://www.codebuddy.cn/docs/workbuddy/Task-Management)：按状态找到需要处理的任务，常用任务置顶。
- [WorkBuddy 结果查看](https://www.codebuddy.cn/docs/workbuddy/Results)：把任务产出集中在结果区域。

## 交付方式

共用工作台同时服务 Web、四种桌面目标、Android 和 iOS。版本号与 Android／iOS build number 一起递增；新版本需重新通过真实服务浏览器流程和各原生客户端的已安装应用任务验收，不能复用 rc.1 的结果声明 rc.2 通过。新增浏览器流程进入 Web 打包必需用例清单。

真实模型验收仍以 [LIVE-ACCEPTANCE.json](LIVE-ACCEPTANCE.json) 为准。本批默认使用内置 mock 和本机协议 fixture 验证实际服务、工具与界面，不修改真实模型凭据或把确定性测试标为 live。iOS 真机签名、生产签名、公证及商店发行继续单独记录。
