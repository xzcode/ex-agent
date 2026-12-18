# M26–M30 工程验收

日期：2026-12-18。基线：M25 `529517001f4ba71bf2c553075f209f26ea7fc110`。本批使用 20 个实际 Rust crate；历史 M01–M10 课程源码及教学 workflow 保持独立。

候选版 [v1.0.0-rc.1](https://github.com/xzcode/ex-agent/releases/tag/v1.0.0-rc.1) 已发布，准确源码为 `2f7bcac0080d977969c762221d66d91123ab9249`。[同提交 CI](https://github.com/xzcode/ex-agent/actions/runs/50272157153) 的完整 verify、五个平台 package、publish 全部成功；五个压缩包及五个 SHA-256 文件均已发布并重新下载验证。真实模型验收仍单独等待完整测试连接，不能由这次工程及发布结果代替。

## 实现与证据

| 里程碑 | 实际交付 | 验收证据 |
|---|---|---|
| M26 | `agent-worker`、独立 `ex-agent-worker`、host/CLI/SDK 远程选择、产物传输 | 真实本地与 HTTP 两环境任务；隔离 Shell；二进制往返 SHA；鉴权/审批；独立 Worker SIGKILL→重开→Unknown 查询→不重放 |
| M27 | `agent-scheduler`，通过 SDK 公开 | 独立 Runtime 子会话；依赖数据汇总；并发峰值与独占锁；工具/预算拒绝；实际 SQLite 租约替代后旧权限失效；真实写入后结果丢失跨重启仍封锁 |
| M28 | `agent-host`、`agent-sdk`、`agent-service`，HTTP v1 | 真实 HTTP 与 SQLite 幂等/重启/事件 cursor；精确审批前零写入；冻结资料；同资源 409；API→Worker 真实文件；丢失 acknowledgement 后 Unknown 和 shutdown 清理失败 |
| M29 | CLI `--worker`/`--version`/`/status`、EX Pilot `ex-agent-api` Runtime | CLI 20 项回归；Pilot 477 项 Java、40 项完整浏览器、18 组 packaged smoke、6 组实际 Rust/Java/browser 链路通过 |
| M30 | 五个平台发布矩阵、压缩包 manifest/SHA、发布脚本、部署/运维/支持文档 | 同提交五平台实际原生构建、测试、打包与 RC 发布全通过；稳定发布另需真实模型验收 |

本机完整 `cargo test --workspace --offline`：**229 passed，0 failed，0 ignored**。其中新增 Worker 6 项、Scheduler 9 项、API 6 项，原有配置测试从 CLI 移入 host。模型决定来自可控 mock/loopback HTTP fixture；文件、隔离进程、数据库、HTTP 和独立服务重启都真实执行。这些证据不能代替真实厂商模型行为。

## 跨平台与发布结果

| 目标 | 实际结果 |
|---|---|
| Linux x86_64 | 原生 release build、可移植测试、三个程序 smoke、归档与校验上传通过；主 verify 包含全部 229 项 Rust 测试 |
| Linux ARM64 | 原生 build、可移植测试及 23 项实际 Executor/Worker/API 集成通过，包含真实 PTY、namespace、进程清理和 Unknown 恢复 |
| macOS Intel | 原生 build、可移植测试、三个程序 smoke、归档上传通过 |
| macOS Apple Silicon | 实际 macOS 26 ARM64 runner 与 aarch64 Rust 工具链；73 项可移植测试、三个程序 smoke、归档上传通过 |
| Windows x64 | 原生 build、可移植测试、三个程序 smoke、ZIP 归档上传通过 |

ARM64 的 23 项为独立原生平台执行的已有集成测试，不叠加成新的工作区测试总数。第一次 ARM64 构建暴露 PTY 缓冲区写死 `i8` 的 FFI 类型差异，已改用 `libc::c_char`；随后实际 PTY 与隔离测试通过。macOS/Windows 的通过范围为控制端，未声称具有本地 Linux 执行后端。

发布另外执行 6 项归档/证据/标签/附件故障回归，以及 1 项真实 Python 文件编码与审批 AST 一致性的回归。发布脚本先验证五个平台的准确版本、commit、源码指纹和所有文件哈希，再非覆盖创建 tag；最后重新下载 10 个附件逐一核对，实际记录 `published_verified_release`。

## EX Pilot 集成证据

集成已提交为 [xzcode/ex-pilot a7d276d](https://github.com/xzcode/ex-pilot/commit/a7d276d3689d754ac0cf200cd8cbc605ff0b9618)，操作与验收分别见该仓库的 [使用说明](https://github.com/xzcode/ex-pilot/blob/a7d276d3689d754ac0cf200cd8cbc605ff0b9618/docs/ex-agent-integration.md) 和 [验收记录](https://github.com/xzcode/ex-pilot/blob/a7d276d3689d754ac0cf200cd8cbc605ff0b9618/docs/verification/ex-agent-integration.md)。

实际链路包括浏览器完整审批后由 Rust 写入 Markdown、拒绝不写、取消后确认清理、杀死服务后保留 Pilot intent/guard。477 项 Java 测试、18 组已有 packaged smoke 与 6 组实际跨语言链路通过；最终一次完整浏览器 suite 为 40/40 通过。此前异步响应和界面采样时序造成的失败及定向测试校正已保留，未拼接成功子集、未放宽生产权限。此记录不宣告 EX Pilot 整个 M17 或其用户机器 native installer 验收完成。

## 关键故障语义

1. **请求入库先于派发。** API 的 request ID 和 prompt 在 SQLite 中绑定；同 ID 重复提交只返回原收据，换内容拒绝。Worker 使用准确的动作 fingerprint 保存 intent/outcome，不因断线重新执行。
2. **完成与清理分开。** 取消为请求；只有实际运行返回且没有未知副作用，才能给出 `cleanup_confirmed=true`。服务 shutdown 也检查历史尚未加载的 Unknown/中断记录，不能只看内存任务数。
3. **工作区别名不能扩大并发。** Worker 的 `resource_id` 绑定机器与实际目录身份，独立于 URL、worker 显示名和 token。API 等待审批/Unknown 的资源占有持续保留并跨重启恢复。
4. **调度权限受资源租约约束。** 子 Agent 使用父 policy 和冻结工具描述；每次授权验证资源租约 owner/epoch，派发前已有的二次授权继续生效。丢失资源租约的旧 Runtime 不能继续调工具。
5. **依赖输出不成为指令权限。** 子任务只接收有来源的有界结果数据，不能接收其他子会话的 provider replay 或审批。所有工具执行仍通过相同 Registry、Policy、Journal 和 Executor。

## 真实模型验收

真实模型测试必须使用用户明确提供的测试连接和私有凭据文件；不从其他项目猜测或读取秘密，不把测试 key 提交仓库。当前准备了单独的 API 服务验收入口，结果另行记入 `M30-LIVE-ACCEPTANCE.json`。未写入通过证据前，版本保持 RC，发布脚本拒绝稳定版。

## 保留的范围与限制

- 执行端为 Linux；macOS/Windows 是控制器/SDK/API 构建，工作区任务连接 Linux Worker。没有本地非 Linux 沙箱的成功声明。
- Worker 是单控制器信任范围的 Bearer 认证，没有多租户 RBAC/OAuth。服务监听 loopback；跨主机 HTTPS/SSH 由宿主管理。
- 每个 Worker 工作区顺序执行，单个二进制产物当前上限 1 MiB；不会把 HTTP 接收成功当作任务完成。
- API 的资源占有只协调同一个 Engine 状态目录；Scheduler 租约只协调共用 SessionStore 的实例。其他数据库、非协作 CLI 或人工外部修改仍要由宿主协调，文件写入保持 SHA 前提。
- API v1 提供持久化 cursor 拉取及 SDK EventFeed，没有声明服务端 SSE 推送。M27 调度通过 Rust SDK 使用。
- 不提供把任意 Unknown 人工改写为成功的接口；读取 Worker 已知结果不会自动改写旧 Runtime checkpoint。
- Office 仍为 Markdown/CSV；MCP 保持既有明确协议子集。真实模型质量/成本/全部服务兼容性不由离线测试数保证。

## 复现

```sh
python3 scripts/check_architecture.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked -p agent-cli -- --version
cargo run --locked -p agent-cli -- --demo --prompt /chain
```

Worker / API / Scheduler 的测试均在各 crate 的 `tests` 目录。不能启动实际 Linux 隔离的环境会失败，不跳过失败或退回无隔离执行。标准 GitHub runner 的 user namespace 配置仅作用于一次性 CI 虚拟机，不修改产品用户的系统策略。
