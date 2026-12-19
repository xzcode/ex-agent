# EX Agent 独立客户端使用指南

## 产品与执行位置

EX Agent 的 Web、桌面、Android 和 iOS 客户端均在本仓库维护。它们直接连接 `ex-agent-service`，不需要安装 EX Pilot。桌面应用捆绑本仓库服务与 Web 资源；手机应用负责连接和会话导航，任务执行在已连接的宿主或 Linux Worker。

新桌面安装默认提供明确标注的离线演示模型，可发送 `/chain` 验证工具链与界面。它不消耗模型 API，也不是账号登录或真实模型运行。实际模型来自宿主配置的连接；模型名称、Profile 与环境选择均来自服务端 catalog。

## Web

原生控制器发布包包含 `ex-agent-service` 与 `apps/web`。将服务配置和状态目录放在模型工作区之外。按 `service.example.toml` 配置监听、环境变量口令和 `[engine]`，再启用 `[browser]`：

```toml
[browser]
origin = "http://127.0.0.1:7811"
assets = "/absolute/installed/ex-agent/apps/web"
```

通过 `ex-agent-service --config /private/service.toml` 启动，在浏览器打开已配置的 origin。访问口令是服务端指定环境变量中的 EX Agent 连接口令，与模型 API Key 是两种凭据。浏览器将访问口令用于一次登录，服务下发 HttpOnly 会话；页面不把口令保存在 localStorage。

异机访问由管理员配置有效证书的 HTTPS 反向代理，保留准确 Host，禁止开放未认证的原始服务。`[browser].origin` 必须等于用户实际访问的 HTTPS origin。服务监听仍为 loopback；跨来源请求不会因代理而获得 CORS 授权。手机只接受系统信任的 HTTPS 地址。

## 桌面

安装对应平台的 EX Agent 包后，启动器创建自己的私有数据目录，启动所捆绑的服务，并进入本地工作台。它使用临时 loopback 端口和一次性启动交换，浏览器 URL 不包含访问口令。

宿主模型、工作区、Profile 与 Worker 配置可通过私有数据目录的 `desktop.toml` 中 `[engine]` 段设置，结构与 `service.example.toml` 的 `[engine]` 一致。模型配置和所需凭据环境变量按 `docs/ENGINE_GUIDE.md` 管理。已有会话保留原始模型/环境绑定，切换模型通过创建新的会话进行。

关闭由桌面端拥有的服务会请求任务清理。清理未确认时保留 Unknown 记录；下一次启动不能自动重发未知操作。连接远程宿主的手机/Web 页面退出不会向远程服务发送任务取消。

Windows 与 macOS 目前使用已配置的 Linux Worker 完成受限工作区和进程执行。原生桌面外壳不会新增没有隔离的本地执行后端。Linux 的本地执行仍要求原有内核能力实际检查通过。

## 手机

安装 EX Agent Android 或 iOS 对应包后，在连接页添加 HTTPS 地址与显示名称。保存的是连接信息，登录会话由系统 WebView cookie 管理。切换到其他 origin、忘记连接和显式退出会清理或重新验证相应会话。

移动工作台提供任务、对话、结果与活动入口。可以创建已授权模型/环境的会话、查看同一宿主上的历史和运行状态、发送新任务，并审阅确切工具请求后批准或拒绝。应用前台恢复时重新读取状态与事件游标。

Android 调试 APK、iOS 模拟器包和未签名设备归档分别标注。iOS 设备归档需要 Apple 签名才能安装到真机，模拟器通过不能替代真机或商店验收。原生构建与安装步骤见 [clients-native.md](clients-native.md)。

## 常用操作

- 新建会话：选择宿主允许的模型、Profile 和环境。Basic 不要求工作区；Coding/Office 使用已授权环境。
- 查找会话：使用列表搜索和状态筛选，或用 Command/Ctrl+K 快捷查找。
- 发送：在输入区编辑任务，按界面发送按钮或 Command/Ctrl+Enter；中文输入法组合期间不会误触发送。
- 审批：打开完整工具名、参数、作用域和指纹，确认后只批准这一动作；待审批与运行中状态分开展示。
- 归档与命名：通过会话操作修改名称或归档。并发修改冲突时重新读取，不覆盖另一端的新修改。
- 恢复：网络断开不代表任务失败。若提交结果未知，保留原请求并查询持久回执；不要把“尚未找到回执”当成未执行的证明。

跨端同步使用同一服务的会话和持久事件。它不把两个独立服务的数据自动合并，也不承诺外部工具恰好执行一次。
