# 构建、部署与发布

## 当前版本与历史证据

当前开发版本为 **1.0.1-rc.1**，包含已发布 v1.0.0 之后的 CLI 体验改进。当前发布说明使用 [RELEASE-NOTES.md](RELEASE-NOTES.md)，验收入口使用 [LIVE-ACCEPTANCE.json](LIVE-ACCEPTANCE.json)。当前记录为 `pending`、检查项为空，只允许按候选版规则构建；它不是新的稳定版，也没有新的真实模型通过声明。

历史 [M30 发布说明](M30-RELEASE-NOTES.md)及 [M30 真实模型报告](M30-LIVE-ACCEPTANCE.json)原样保留，记录 v1.0.0 的发布及其被测源码。历史报告的 `passed` 不参与当前版本的验收判定。候选包同时携带当前说明、英文与中文 README、[CLI 离线验证说明](CLI-UX-VERIFICATION.md)和原 M30 历史文件，便于核对每份证据的范围。

## 支持范围

| 平台 | CLI / Rust SDK / HTTP API | 工作区与 Shell 执行 |
|---|---|---|
| Linux x86_64、ARM64 | 原生构建 | 要求 openat2、user/mount/network/IPC/PID namespaces、chroot、seccomp，启动时实际探测 |
| macOS Intel、Apple Silicon | 原生控制器构建 | 选择配置好的 Linux Remote Worker；本地文件/进程隔离后端尚未实现 |
| Windows x64 | 原生控制器构建 | 选择配置好的 Linux Remote Worker；本地文件/进程隔离后端尚未实现 |

“能够构建控制器”不代表该平台已有本地沙箱。沙箱不可用时明确失败，不在宿主无隔离运行模型命令。macOS/Windows 的状态目录由当前 OS 用户访问控制保护；Unix 另强制 0700/0600。发布的是命令行程序及服务，当前没有桌面安装器、签名或公证。

模型协议适配包括 OpenAI Responses、Claude Messages、Chat Completions、Gemini。确定性测试验证各自 HTTP/SSE 和工具闭环；真实 API 证据见单独的验收记录，仅对其中实际测试的连接/模型作 live 声明。默认 mock 的模型决定与用量均是模拟。

## 安装和运行

从 GitHub Release 下载与 CPU/系统一致的压缩包，并校验同名 `.sha256`。压缩包包含三个程序：

- `ex-agent`：独立 CLI，`--help`、`--version`、`/status` 提供配置和状态信息。
- `ex-agent-service`：结构化 HTTP API v1，通过私有宿主配置启动。
- `ex-agent-worker`：Linux 执行端，运行在固定工作区，保留独立的私有请求记录。

先运行 `ex-agent --demo --prompt /chain` 验证安装。实际模型工作使用仓库外的配置文件和环境变量凭据；程序不自动加载 `.env`。SDK 通过 Git/path dependency 集成，当前 `publish=false`，没有宣称发布到 crates.io。

```sh
ex-agent --config /private/agent.toml --connection configured-model \
  --profile coding --workspace /projects/example \
  --db /private/state/sessions.sqlite --session coding-1

ex-agent-service --config /private/service.toml
ex-agent-worker --config /private/worker.json --listen 127.0.0.1:7812
```

服务与 Worker 的配置、状态目录、令牌和验收合同必须位于可写工作区之外。运行服务的账户只需管理明确配置的项目；不要以系统目录作为工作区。两个监听器默认仅 loopback。跨主机接入使用经身份验证的 SSH 转发或由管理员维护的 HTTPS 终止，外侧也须保留 Bearer 验证，禁止公开无认证代理。令牌在宿主环境变量中配置，例子不含密钥。

API 详见 [api.md](api.md)，Worker 详见 [workers.md](workers.md)，嵌入式多 Agent 详见 [scheduler.md](scheduler.md)。服务的工作区/连接/角色/worker allowlist 是上限；API 请求不能借自行传路径增加执行权限。精确动作指纹审批、暂停、显式恢复及 Unknown 行为与 CLI 一致。

## 运维

收到停止信号后，先停止新请求，取消在途任务并等待清理。Unknown 不是失败回滚证明，不能删除记录或自动重放；应核对真实产物、worker journal 与进程状态。服务重启恢复私有状态和事件序号，但不自动重新派发中断请求。

备份时先停止服务及相关 Worker，等待已知运行清理完成，再备份私有状态目录、宿主配置与工作区的相应版本。SQLite 在运行时使用 WAL，不能只复制一个仍在写入的 `.sqlite` 文件。秘密文件采用与数据库相同或更严格的访问控制，不进入普通日志或 Git。

升级前保存原二进制及状态目录快照。协议主版本为 API v1、Worker v1，Runtime event v2、Session schema v1。版本不匹配或配置/目录/凭据作用域改变必须显式拒绝；不要以“兼容模式”重放未知副作用。降级应使用对应版本的备份副本，避免用旧程序改写新状态。

## 发布门禁

`engine.yml` 先进行完整 Linux 工程门禁，包括通过实际 PTY 核对 CLI 人类展示、脚本输出和确切审批；随后在五个平台构建原生二进制、测试可移植 Core/调度/存储并运行 CLI 接口。`package_release.py` 写入准确版本、commit、target、能力说明和逐文件 SHA-256。只有全部平台产物存在、总校验和匹配且内嵌 manifest 与本次 commit 一致，发布脚本才创建 GitHub Release。

已有 tag 指向其他 commit 时发布失败，不能覆盖。发布操作串行执行；已有 Release 必须处于已发布状态并具有全部正确附件，未完成的 draft 或上传不当作成功。RC 显式标记 prerelease，不能冒充稳定版。

稳定版要求当前 `docs/LIVE-ACCEPTANCE.json` 有真实模型验收记录，Basic、Coding、Office 三项分别通过且清理已确认。记录绑定被测 commit 和源码指纹，发布时同时核对 Git 历史与当前源码。指纹只规范化本工作区的发布版本号及文本换行，因此允许相同实现从 RC 提升为稳定版；Rust 代码、依赖版本、构建配置或 live 验收脚本变化都使旧证据失效。缺少凭据不会被 mock 测试代替。

当前记录为 `pending` 时，RC 可以接受完整离线工程门禁并产出开发候选包，稳定版仍被拒绝。当前记录一旦声称 `passed`，RC 与稳定版都必须验证其源码指纹；过时的通过记录不能通过更改版本号来沿用。`scripts/test_release.py` 实际构造 Git 历史和五种压缩包，回归验证历史 M30 报告隔离、pending 的 RC/稳定版分支，以及过时 passed 记录对 RC 的拒绝。

## 单独运行真实模型验收

在 Linux 执行主机创建仓库和 workspace 之外的私有凭据文件，权限设为 0600。文件按 `KEY=value` 读取，不作为 Shell 脚本执行：

```dotenv
EX_AGENT_PROVIDER=openai_responses
EX_AGENT_BASE_URL=https://api.openai.com/v1/
EX_AGENT_MODEL=gpt-6-luna
EX_AGENT_API_KEY=YOUR_PRIVATE_KEY
```

以上为历史 M30 验收使用的 OpenAI Responses 配置示例；模型仍需在自己的账号中可用，当前候选版没有借此声明已完成真实验收。使用 Chat Completions 兼容服务时，Provider 改为 `chat_completions` 并填写该服务的实际 API 基础地址；其他协议可使用 `anthropic` 或 `gemini`，地址必须对应实际协议。确认账号、模型及测试费用后，在待验收的确切 Git commit 上构建服务，并运行：

```sh
cargo build --locked -p agent-service
python3 scripts/live_acceptance.py --service-binary target/debug/ex-agent-service \
  --root /private/ex-agent-live --prepare-only
python3 scripts/live_acceptance.py --service-binary target/debug/ex-agent-service \
  --root /private/ex-agent-live --credentials-file /private/credentials.env \
  --report /private/live-report.json
```

`--prepare-only` 启动实际 HTTP 服务并创建三个 Profile 会话，模型请求数保持零。实际验收分别核对工具链算术、先失败后修复再通过的隔离 Python 测试、真实 Markdown/CSV 及独立求和。审批器只允许固定测试命令、指定文件及校验过的内容，测试文件不得修改。每次使用新的私有目录，中断任务不自动重放。

脚本只输出脱敏报告，原始事件、服务日志和模型资料留在私有目录。需要发布稳定版时，把当前源码实际通过的脱敏记录保存为 `docs/LIVE-ACCEPTANCE.json` 并审阅；历史 `docs/M30-LIVE-ACCEPTANCE.json` 保持不变。不要提交凭据、原始日志或服务数据库。

标准托管 runner 的架构依据：[GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)。发布命令语义依据：[gh release create](https://cli.github.com/manual/gh_release_create)。

OpenAI 官方地址与请求格式依据：[Responses API](https://developers.openai.com/api/reference/resources/responses/methods/create)；模型工具调用的协议范围依据：[GPT-6 Luna](https://developers.openai.com/api/docs/models/gpt-6-luna)。
