# EX Agent 下载与首次运行

本指南对应 **1.1.0-rc.5**。下列文件名来自当前打包脚本；只有在 [GitHub Releases](https://github.com/xzcode/ex-agent/releases) 中出现该候选版及对应附件后，才表示可以下载。请以该次 Release 的 commit、`EX-Agent-1.1.0-rc.5-client-manifests.json` 和同名 `.sha256` 文件核对产物。构建目标列表本身不代表所有平台已经发布。

## 1. 选择下载文件

| 要使用的客户端 | Release 附件 | 安装或部署方式 |
| --- | --- | --- |
| Windows x64 桌面 | `EX-Agent-1.1.0-rc.5-windows-x86_64-setup.exe` | 运行安装器，再从开始菜单打开 EX Agent；需可用的 WebView2 运行时。 |
| macOS Apple Silicon 桌面 | `EX-Agent-1.1.0-rc.5-macos-arm64.dmg` | 打开 DMG，把 EX Agent 拖入 Applications。 |
| macOS Intel 桌面 | `EX-Agent-1.1.0-rc.5-macos-x86_64.dmg` | 同上，选择 Intel 包。 |
| Linux x86_64 桌面 | `EX-Agent-1.1.0-rc.5-linux-x86_64.deb` | 在兼容的 Debian/Ubuntu 桌面系统安装 DEB；需 GTK3 / WebKitGTK 4.1。 |
| Android | `EX-Agent-Mobile-1.1.0-rc.5-android-debug.apk` | 安装 APK；Android 8 / API 26 起，系统 WebView 111 或更高。 |
| Android 完整分发材料 | `EX-Agent-1.1.0-rc.5-android.zip` | 含同一 APK、签名说明、许可证和包内清单。 |
| iOS 开发包 | `EX-Agent-1.1.0-rc.5-ios-development.zip` | 包内分别提供 Simulator ZIP 和未签名设备归档；见下文。 |
| Web 静态客户端 | `EX-Agent-1.1.0-rc.5-web.zip` | 解压后由配套 `ex-agent-service` 提供 `apps/web`，需要同一版本及源码的服务。 |

需要部署服务或 Linux Worker 时，下载控制器压缩包。它们包含 `ex-agent`、`ex-agent-service`、`ex-agent-worker` 和配置示例：

| 系统 / CPU | 控制器附件 |
| --- | --- |
| Linux x86_64 | `ex-agent-1.1.0-rc.5-x86_64-unknown-linux-gnu.tar.gz` |
| Linux ARM64 | `ex-agent-1.1.0-rc.5-aarch64-unknown-linux-gnu.tar.gz` |
| macOS Intel | `ex-agent-1.1.0-rc.5-x86_64-apple-darwin.tar.gz` |
| macOS Apple Silicon | `ex-agent-1.1.0-rc.5-aarch64-apple-darwin.tar.gz` |
| Windows x64 | `ex-agent-1.1.0-rc.5-x86_64-pc-windows-msvc.zip` |

图形桌面用户选择上面的安装器；Linux ARM64 当前提供控制器，桌面 DEB 的目标为 x86_64。

## 2. 桌面安装与第一个任务

Linux 在下载目录执行：

```sh
sha256sum -c EX-Agent-1.1.0-rc.5-linux-x86_64.deb.sha256
sudo apt install ./EX-Agent-1.1.0-rc.5-linux-x86_64.deb
ex-agent-desktop
```

macOS 用 `shasum -a 256 -c 文件名.dmg.sha256` 校验相应 DMG。将应用拖入 Applications 后打开 `/Applications/EX Agent.app`。当前 RC 采用开发预览分发，尚无 Developer ID 公证。确认下载来源与校验和并尝试打开后，若系统提示开发者无法验证或未公证，可按 Apple 的[单个应用放行步骤](https://support.apple.com/en-us/102445)：系统设置 → 隐私与安全性 → 仍要打开 → 打开。文件损坏、被篡改或恶意软件警告应先核对产物并重新下载，不按未公证提示处理。

Windows 可在 PowerShell 中运行 `Get-FileHash .\EX-Agent-1.1.0-rc.5-windows-x86_64-setup.exe -Algorithm SHA256`，与同名 `.sha256` 内容比较，再运行安装器。生产代码签名尚未配置，具体签名状态以该次分发清单为准。记下安装目录，后面的模型配置需要直接启动其中的 `ex-agent-desktop.exe`。

首次启动会自动打开本机工作台。在首页输入框底栏选择 `mock` / 通用（Basic），在上沿选择“无需工作区”，输入 `/chain` 后点击“发送任务”。工作台会创建会话并开始一次执行。也可从顶部“新建会话”先创建空会话，再发送任务。执行记录应包含 `add`、`multiply`，最后得到 `600`。这是明确标注的离线模型演示，工具和服务实际运行；不需要模型 API Key，也不消耗模型 API。

### 桌面与多设备的关系

桌面应用拥有自己的本机服务，端口每次启动动态分配，地址仅绑定 loopback。当前桌面窗口连接这个自有服务，不能把其 `127.0.0.1` 地址原样作为手机连接地址。

Web、Android 和 iOS 连接**同一个已配置的服务**时共享该服务的会话和持久事件。要让手机与 Web 共用任务，按第 4 节部署固定 HTTPS 宿主；分别启动的桌面实例和其他服务拥有各自的数据，不会自动合并会话。

## 3. 给桌面配置真实模型

先结束或取消正在执行的任务，关闭 EX Agent 并等待其服务退出，再编辑配置。模型连接在宿主启动时加载；改完配置或凭据后，需要重新启动桌面应用并新建会话选择该连接。

### 找到 desktop.toml

应用首次启动会创建数据目录；`desktop.toml` 可由你在该目录新建。应用使用 Tauri 的 `app_data_dir`，产品 ID 为 `com.exzone.agent.desktop`：

| 系统 | desktop.toml 的位置 |
| --- | --- |
| Windows | `%APPDATA%\com.exzone.agent.desktop\desktop.toml`，通常位于 `C:\Users\<用户名>\AppData\Roaming\com.exzone.agent.desktop\desktop.toml` |
| macOS | `~/Library/Application Support/com.exzone.agent.desktop/desktop.toml` |
| Linux，未设置 XDG_DATA_HOME | `~/.local/share/com.exzone.agent.desktop/desktop.toml` |
| Linux，设置了绝对路径 XDG_DATA_HOME | `$XDG_DATA_HOME/com.exzone.agent.desktop/desktop.toml` |

这些位置由当前[桌面启动代码](../apps/desktop/src-tauri/src/main.rs)、[产品标识](../apps/desktop/src-tauri/tauri.conf.json)和 [Tauri 数据目录规则](https://v2.tauri.app/reference/javascript/api/namespacepath/#appdatadir)确定。Windows 的应用数据目录是 Roaming AppData，与安装程序目录不同。服务状态固定保存在同一目录的 `state/`。

### 创建模型配置和允许项

在同一私有数据目录新建 `models.toml`，下面是 OpenAI Responses 的最小示例。把模型占位值换成账号实际可用的模型 ID：

```toml
default_connection = "openai"

[connections.mock]
provider = "mock"
model = "deterministic"

[connections.openai]
provider = "openai_responses"
model = "YOUR_OPENAI_MODEL"

[connections.openai.http]
base_url = "https://api.openai.com/v1/"
api_key_env = "OPENAI_API_KEY"
```

在 `desktop.toml` 中写入：

```toml
[engine]
engine_config = 'FULL_ABSOLUTE_PATH_TO_MODELS_TOML'
allowed_connections = ["mock", "openai"]
allowed_profiles = ["basic"]
allowed_workspaces = []
allowed_workers = []
```

把 `FULL_ABSOLUTE_PATH_TO_MODELS_TOML` 替换为上一步文件的完整绝对路径。TOML 不会替你展开 `~`、`$HOME` 或 `%APPDATA%`；Windows 路径可放在上例的单引号中，保留普通反斜杠。不要把 `state_dir` 改到项目目录，桌面启动器始终使用自己的 `state/`。配置文件和状态目录必须位于模型可写工作区之外；Unix 上保留目录 0700、私有配置文件 0600 的权限。

其他模型协议和 Worker 字段见 [config.example.toml](../config.example.toml) 与[引擎指南](ENGINE_GUIDE.md)。GUI 选择已经配置并允许的连接，当前没有在界面内编辑模型密钥的入口。

### 把凭据交给实际启动进程

服务继承桌面启动器的环境。程序不会自动读取 `.env`；在一个终端设置变量后，另从 Finder 或开始菜单启动的应用不能据此保证获得该变量。下面的方法在当前启动过程中隐藏输入凭据，不把真实 Key 写入命令历史。

Linux：

```sh
/bin/bash -c '
read -r -s -p "OpenAI API key: " OPENAI_API_KEY
printf "\n"
export OPENAI_API_KEY
exec /usr/bin/ex-agent-desktop
'
```

macOS，应用已安装到 Applications：

```sh
/bin/bash -c '
read -r -s -p "OpenAI API key: " OPENAI_API_KEY
printf "\n"
export OPENAI_API_KEY
exec "/Applications/EX Agent.app/Contents/MacOS/ex-agent-desktop"
'
```

Windows PowerShell，先从 EX Agent 快捷方式的“目标”或安装目录确认实际 EXE 路径：

```powershell
$exAgentExecutable = (Read-Host "ex-agent-desktop.exe 的完整安装路径").Trim('"')
if (-not (Test-Path -LiteralPath $exAgentExecutable -PathType Leaf)) {
    throw "找不到所选 EX Agent 程序"
}
$exAgentSecret = Read-Host "OpenAI API key" -AsSecureString
$exAgentCredential = [System.Management.Automation.PSCredential]::new("ex-agent", $exAgentSecret)
$env:OPENAI_API_KEY = $exAgentCredential.GetNetworkCredential().Password
try {
    Start-Process -FilePath $exAgentExecutable -Wait
} finally {
    Remove-Item Env:OPENAI_API_KEY -ErrorAction SilentlyContinue
    $exAgentCredential = $null
    $exAgentSecret = $null
}
```

重新启动后，新建会话并选择 `openai`，发送实际任务。已有会话保持原来的模型和环境绑定。上面的凭据只适用于该次启动；下次启动可再次输入，或由你自己的操作系统启动环境管理它。

若模型没有出现在下拉列表，核对 `engine_config` 的绝对路径、`models.toml` 的连接名，以及 `allowed_connections`，然后完整退出并重启。模型名称、账号权限或凭据错误应在宿主配置中修正。

### Coding、Office 和 Linux Worker

Basic 的算术工具可在各桌面平台使用。文件、项目和进程任务需要明确配置环境：

- Linux 本地工作区：把已存在的完整 canonical 路径加入 `allowed_workspaces`，允许相应的 `coding` / `office` Profile，并通过[本地执行能力检查](local-execution.md)。
- Windows / macOS：先按 [Worker 指南](workers.md)部署 Linux Worker，在 `models.toml` 配置对应 `[workers.<名称>]`，把该名称加入 `desktop.toml` 的 `allowed_workers`，并允许所需 Profile。通过启动环境提供 Worker 配置指定的令牌；新建会话时选择该 Worker。
- 远程 Worker 的工作区由 Worker 宿主固定，不把 Windows 或 macOS 本地路径当作远程项目路径。Linux 隔离能力不可用时不会转为无隔离执行。

## 4. 启动 Web，并为手机提供 HTTPS 宿主

已有宿主时，管理员直接提供 HTTPS origin 和 EX Agent 访问口令；手机不需要模型 API Key。自己部署时，使用控制器包中的服务与同包的 `apps/web`，或来自相同版本、相同 commit 的 Web ZIP。

下面以 Linux 控制器解压目录为例。在项目之外新建私有 `service.toml`，替换两个绝对路径：

```toml
listen = "127.0.0.1:7811"
bearer_token_env = "EX_AGENT_SERVICE_TOKEN"

[engine]
state_dir = "/ABSOLUTE/PRIVATE/service-state"
allowed_profiles = ["basic"]
allowed_connections = ["mock"]
allowed_workspaces = []
allowed_workers = []

[browser]
origin = "http://127.0.0.1:7811"
assets = "/ABSOLUTE/CONTROLLER/apps/web"
```

使用独立的高熵访问口令（32–4096 个无空白可见 ASCII 字符）。在解压目录中从 Bash 启动服务：

```sh
/bin/bash -c '
read -r -s -p "EX Agent workspace access token: " EX_AGENT_SERVICE_TOKEN
printf "\n"
export EX_AGENT_SERVICE_TOKEN
exec ./ex-agent-service --config "/ABSOLUTE/PRIVATE/service.toml"
'
```

在同一台机器的浏览器打开 `http://127.0.0.1:7811`，用刚才的访问口令登录。真实模型配置沿用第 3 节：给 `[engine]` 增加 `engine_config`，调整连接/Profile/环境允许项，并把相应模型凭据提供给实际服务进程。

跨设备使用时，由管理员在这台宿主前配置系统信任证书的 HTTPS 反向代理，把固定域名转发至 loopback 服务。把 `[browser].origin` 改为用户实际访问的完整 origin，例如 `https://agent.example.com`，不附加路径前缀；更改后重启服务。

| 代理入口 | 应保留的认证和请求行为 |
| --- | --- |
| `/v1/...` 原始 API 与 Worker API | 保留调用者的 `Authorization: Bearer …`，由对应服务验证。 |
| `/`、静态资源、`/api/bootstrap`、`/api/auth` | 允许载入工作台并完成登录；`/api/auth` 接收用户输入的宿主访问口令。不要为这些浏览器请求注入或强制要求 Bearer Header。 |
| `/api/v1/...`、`/api/logout` | 使用服务下发的 HttpOnly cookie；保留 Cookie / Set-Cookie，修改请求保留准确 Origin 和 `X-EX-Agent-CSRF`。不要混入 Bearer Header。 |

代理必须保留与 `[browser].origin` 一致的 Host，包括显式配置的端口。此客户端使用同源服务，不通过开放 CORS 连接另一套 API。完整字段、协议与部署边界见 [CLIENTS.md](CLIENTS.md#web)、[API 指南](api.md)和[发布/部署指南](RELEASE.md)。

## 5. Android 与 iOS 首次连接

Android 下载并校验 APK后，用手机的系统安装器打开；开发设备也可使用已经配置好的 Android Platform Tools：

```sh
adb install ./EX-Agent-Mobile-1.1.0-rc.5-android-debug.apk
```

APK 使用开发证书，不能作为生产商店签名版本。不同开发构建的证书可能不同，安装或更新时应核对分发清单。

iOS 开发 ZIP 内包含：

- `EX-Agent-Mobile-1.1.0-rc.5-ios-simulator.zip`：用于 Xcode Simulator。
- `EX-Agent-Mobile-1.1.0-rc.5-ios-device-unsigned.xcarchive.zip`：未签名的设备归档，供有 Apple 签名和 provisioning 配置的开发者使用；当前没有可直接安装到 iPhone 的已签名 IPA 或 TestFlight 分发。

在兼容的 Apple Silicon Mac / Xcode 环境中，先从 Simulator 选择并启动 iOS 16.4 或更新的 iPhone 模拟器，再执行：

```sh
unzip EX-Agent-1.1.0-rc.5-ios-development.zip -d ex-agent-ios
ditto -x -k ex-agent-ios/EX-Agent-Mobile-1.1.0-rc.5-ios-simulator.zip ex-agent-ios/simulator
xcrun simctl install booted ex-agent-ios/simulator/EXAgentMobile.app
xcrun simctl launch booted com.exzone.agent.mobile
```

模拟器架构和最低系统以包内 `package-manifest.json` 为准。模拟器任务通过、真机安装、Apple 签名和应用商店发行是分别记录的状态。

打开手机应用后：

1. 添加连接名称与宿主的 HTTPS origin，例如 `https://agent.example.com`。
2. 用宿主提供的 EX Agent 访问口令登录。该口令用于访问工作台；模型凭据仍在宿主。
3. 从侧栏“新任务”进入首页，在输入框附近选择宿主允许的模型、任务类型与执行环境，输入后直接发送；也可打开已有会话继续原配置。连接相同 origin 的 Web 和手机会读取同一宿主的任务记录。

手机要求正常的系统 TLS 信任，不接受 HTTP、忽略证书校验或桌面临时 loopback 地址。关闭手机应用不会主动取消宿主任务；网络提交结果未知时，通过原请求回执检查结果。导出与外部链接的实际行为见[客户端操作指南](CLIENTS.md#导出与外部链接)。

## 日常使用

会话按真实工作区和 Worker 分组，可以搜索、置顶或统一折叠。桌面支持收起导航、专注模式和拖动详情面板宽度；手机使用“会话、对话、执行记录、结果”四个底栏入口。

首页建议会追加到已有草稿末尾，保留原有文字；选择建议不会发送任务。默认 Enter 换行、Command/Ctrl+Enter 发送；在“设置 → 通用”可改为 Enter 发送、Shift+Enter 换行，发送按钮和组合键仍可用。

Command/Ctrl+, 打开分组设置。“阅读”可分别调整正文和代码字号并即时预览；恢复默认字号只改变这两项。阅读字号不缩放整个界面，手机输入框保持至少 16px。偏好保存在当前浏览器来源，同源刷新可恢复，不跨设备同步；桌面动态 loopback 来源不承诺跨重启保留。

Command/Ctrl+/ 或输入框下方快捷键提示打开可搜索帮助。Command/Ctrl+K 搜索操作与已加载会话；从其他弹窗按一次可直接切入，Home/End 选择首尾，再次按 Command/Ctrl+K 或 Escape 关闭。设置和查看操作不提交任务或批准工具。

在详情的“变更”页查看本轮工具返回的差异。“已应用”是成功写入记录，“拟议差异”尚未写入，“Git 快照”可能包含其他来源的修改。每条记录可展开和复制，查看本身不执行工具。完整操作见 [CLIENTS.md](CLIENTS.md#常用操作)，本轮交互范围和验收状态见 [M48–M50 计划](M48-M50-PLAN.md)；差异展示边界见 [M42–M44 计划](M42-M44-PLAN.md)。

## 配置和交付依据

- [桌面包的产物命名与安装验证](../scripts/native/desktop_package.py)
- [手机包的 APK、Simulator、设备归档和签名标记](../scripts/mobile/mobile-package.py)
- [Web ZIP 内容](../scripts/package_web.py)、[控制器包命名](../scripts/release_support.py)、[客户端摘要与校验和](../scripts/client_release.py)
- [桌面启动与环境继承](../apps/desktop/src-tauri/src/backend.rs)、[desktop.toml 加载及固定状态目录](../crates/agent-service/src/main.rs)
- [当前真实模型验收状态](LIVE-ACCEPTANCE.json)、[候选版支持边界](RELEASE-NOTES.md)
