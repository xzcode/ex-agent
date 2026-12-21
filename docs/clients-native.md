# EX Agent 独立客户端

本仓库提供独立 Web、Windows/macOS/Linux 桌面客户端、Android 和 iOS 工程。
所有客户端直接使用 EX Agent 自己的服务与数据，不需要安装或运行 EX Pilot。

## 桌面端

桌面客户端使用 Tauri 系统 WebView，并捆绑同一源码构建的 Rust EX Agent Service
与 Web 工作台。启动时先核验包内文件摘要，再启动自己拥有的 loopback 子进程；
一次性引导凭据只通过进程环境与本机 HTTP Header 交换，浏览器使用 HttpOnly 会话。
凭据不进入 URL、页面脚本或日志。只允许导航到当前拥有的数值 loopback 来源。

首次启动默认 basic/mock，用于明确标识的离线演示。真实模型和工作区需要在应用
私有数据目录的 `desktop.toml` 中配置宿主允许项，字段为 `[engine]` 的 EngineOptions；
状态目录固定为应用数据目录下的 `state`。模型密钥仍由配置中指定的环境变量提供，
不要把密钥写入共享工作区。私有目录位置由系统的应用数据目录决定，产品 ID 为
`com.exzone.agent.desktop`。完整宿主配置说明见 [API 指南](api.md)。

关闭窗口会关闭子进程 stdin 并等待实际停止；超时或异常退出不会显示“清理完成”。
宿主的 checkpoint、未解决的副作用及工作区占用保留原有恢复规则。重新打开应用
不会自动重投任务、批准工具或执行 checkpoint。

Linux 本地执行仍要求既有隔离环境探测通过。macOS 与 Windows 的本地沙箱尚未实现；
这些桌面客户端可以使用 basic 模式或已配置的 Linux Worker。安装成功不表示当地
执行隔离能力自动增加。

## Android 与 iOS

Android Kotlin 与 iOS SwiftUI 应用提供独立连接管理、返回与刷新、原生确认和
前后台生命周期处理，任务页由所连接的 EX Agent HTTPS 服务提供。填写连接名称和
HTTPS 来源后，使用宿主提供的访问凭据登录。模型密钥不保存在手机里。

连接只保存名称与 HTTPS 来源。系统 Cookie 存储保持服务登录；切换来源、忘记当前
连接或断开时清理浏览器数据，旧页面回调和确认会被废弃。返回前台不会自动重发任务，
关闭手机应用不会主动取消宿主任务。断开本地页面与服务端撤销会话是不同操作。

普通系统 TLS 信任、完整来源比较、混合内容和 HTTP 降级拒绝始终有效；没有忽略证书
校验或赋予页面文件/命令执行能力的 JavaScript 桥。工作台外部链接显示完整地址预览，
可复制后在系统浏览器打开；手机导出以可复制的 Markdown 预览提供，详见
[客户端使用指南](CLIENTS.md#导出与外部链接)。HTTPS 服务部署与可达性由宿主配置，
不附带一个公共托管账号服务。

| 平台 | 最低系统 | 当前构建产物 |
| --- | --- | --- |
| Android | Android 8 / API 26，系统 WebView 111+ | 开发签名 APK及包含许可证的分发 ZIP |
| iOS | iOS 16.4 | 模拟器应用 ZIP与未签名 arm64 设备归档 |
| Windows | 系统 WebView2可用 | NSIS安装程序 |
| macOS | macOS 11+ | ARM64或Intel DMG预览包 |
| Linux | GTK3 / WebKitGTK 4.1运行库 | x86_64 DEB |

当前候选版本为 **1.1.0-rc.2**。iOS系统版本字段为1.1.0/build2，同时显示完整候选
版本。Android调试证书不是稳定的生产签名身份；iOS归档仍需Apple签名与provisioning
才能用于真机安装/TestFlight；macOS预览没有Developer ID公证。工作流不会把这些
开发产物写成已完成应用商店发布。

## 构建与验收

`scripts/native/assets.py` 从共享 `assets/brand/ex-agent-icon.svg` 生成平台图标。
使用Python3.12和Pillow11.3.0；安卓构建固定JDK17/Gradle8.13/AGP8.13.2/
Kotlin2.3.10、SDK36。iOS使用工作流记录的Xcode与Simulator版本。
桌面使用Rust1.100.1、Tauri2.13.0及系统原生WebView。

可复用工作流 `.github/workflows/clients-native.yml` 执行策略测试、真实编译、
包身份检查和安装/启动检查，成功后才生成包含确切源码及SHA-256的分发清单。
桌面、Android、iOS 的验收都必须在实际原生 WebView 中操作创建会话、填写任务与
发送按钮，看到确定性 `/chain` 任务完成并显示 `600`。桌面同时验证 Cookie、CSRF、
所选会话、连续事件游标与已确认清理；手机使用真实 EX Agent 服务的 HTTPS 入口，
通过实际登录表单进入工作台。只有任务流通过、原始截图摘要一致且安装检查成功，
才生成可发布分发清单。截图保留原始像素，作为独立发布资产提供。

移动验收生成一次性本地 CA，在专属 Android 模拟器系统信任库或 iOS Simulator
钥匙串中安装根证书；应用继续使用普通平台证书校验。Android 根证书仅通过专属
模拟器的临时 mount namespace 加入 Conscrypt CA 目录，结束后卸载；不改应用
网络安全配置，不关闭 TLS 验证或 SELinux。私有证书、访问凭据、XCTest 临时构建
资源与结果包不进入证据上传目录。真实模型质量、手机真机和公网可达性分别记录。

Android/iOS原生连接及生命周期逻辑部分改写自Apache-2.0授权的EX Pilot源码；
原始LICENSE、NOTICE和来源说明保留在 `apps/native-licenses/`，随应用包分发。
这属于源码复用，不引入EX Pilot运行时依赖。Android还保留实际解析的运行时依赖
内嵌法律文件；桌面保留已解析Rust依赖中的法律文件与来源清单。

所有验收必须引用实际运行的源码和产物；不能仅凭本指南、源码存在或编译通过，
宣称图形交互、认证任务、真机安装、签名或真实模型验收已经完成。
