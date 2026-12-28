# M57：统一视觉与 rc.6 发行收尾

主分支基线 b879842bffdf5d78e80fb856a57997d942c8e32e（rc.5），本批以 M56 提交 6a9b5d8ea88f1b876864a4fd3f4a857c187cd65e 为父提交，线性汇入 M51–M56。各阶段设计与本地证据见 [M51](M51-PLAN.md)、[M52](M52-PLAN.md)、[M53](M53-PLAN.md)、[M54](M54-PLAN.md)、[M55](M55-PLAN.md)、[M56](M56-PLAN.md)。

[M56 同源码分支 CI run 52071282012](https://github.com/xzcode/ex-agent/actions/runs/52071282012) 的 verify 与四桌面、Android、iOS 原生共 7 个 job 全部成功，package/publish 因分支条件跳过。[M55 run 51775050545](https://github.com/xzcode/ex-agent/actions/runs/51775050545) 同样通过 7 项分支门禁。M54 / M53 曾有 iOS 取消；未执行不计为通过。以上为各自源码证据，不替代 rc.6。

- M57 统一任务中心、活动筛选、工具扩展、移动导航选择态、键盘焦点与真实任务状态颜色。上下文占用改用原生 meter，避免原先 inline style 在严格 CSP 下失效；原有数值、未知状态及可访问名称保留，新增真实浏览器断言。
- 整个发行身份统一为 1.1.0-rc.6；Android versionCode 与 iOS build 为 6，iOS 系统版本 1.1.0。新增实际 APK/Info.plist 版本号和 build 校验，不削弱原有安装、认证任务、源码、摘要门禁。
- 保持 RC prerelease 规则及 LIVE-ACCEPTANCE.json pending；不自动发布稳定版、不复用过时的模型报告。MCP 实际连接/编辑、动态工具与 Skill 激活属于后续缺口。
- 更新英文/中文入口、客户端、API、发行说明和路线图；旧截图和验收记录明确标注历史版本。
- 最终 GitHub Actions 在 master 的同一确切源码上执行完整矩阵及 publisher，只有发布日志和实际公开附件均核验才能确认 rc.6 已发行。

## 本地发布预检

rc.6 工作树与本轮重新编译的 Service/Worker 完成 92/92 Web 单测、23/23 真实服务浏览器流程（包含原生 meter 的实际值及无 inline style 检查）、12 张原始截图摘要核对。Rust 格式与架构门禁通过；原生契约 11/11、Web 打包 2/2、发行门禁 8/8、客户端收集器 15/15 专项测试通过。浏览器报告绑定 M56 父提交和 dirty=true，故仅为工作树预验收，不冒充最终发布 commit 的干净 CI。最终是否公开发行以 master 的完整 CI 和 publisher 远端校验为准。
