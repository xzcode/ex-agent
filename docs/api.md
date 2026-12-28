# M28：Rust SDK 与服务 API v1

`agent-host` 将 CLI 原有配置、Provider 构造、Profile、工作区和审批装配提取为共享模块。CLI、`agent-sdk::Engine`、`ex-agent-service` 都使用现有 `agent_core::Runtime`，没有第二个 Agent Loop。前十课保持独立。

## Rust 嵌入

`agent-sdk` 公开 `Engine`、配置和序列化 DTO。Engine 在私有目录维护 SQLite 和宿主进程锁。同一个目录同时只能由一个 Engine 拥有，进程退出会释放 OS 文件锁。引擎支持多个会话；单会话由 SDK 互斥状态和 Core 数据库租约保护。SQLite admission 同时独占对应工作区或认证 Worker 的资源；等待审批和 Unknown 保留占有，重启也不释放，只有已确认清理的终态才能释放。同一资源上的其他新请求返回 409，不静默交错。不同资源和纯计算会话可并行。宿主配置拒绝重复或互相包含的本地工作区。Remote 资源按认证描述中的稳定 `resource_id` 绑定（机器/目录身份与工作区），不按 Worker 名称、token 或转发 URL 区分。

资源 claim 的范围为同一 Engine 状态目录，不协调另一个独立 CLI、另一个服务状态目录或用户手动编辑。宿主必须避免把同一物理工作区交给使用另一份状态目录或不协作的外部执行器；它们不能靠文件路径字符串自动形成分布式锁。

```rust,no_run
use agent_sdk::{CreateSession, Engine, EngineOptions, StartRun};

# async fn example() -> Result<(), agent_sdk::ApiError> {
let engine = Engine::open(EngineOptions {
    state_dir: "/private/ex-agent/state".into(),
    ..Default::default()
})?;
engine.create_session(CreateSession {
    id: "demo".into(), workspace: None,
    profile: "basic".into(), connection: "mock".into(), worker: None,
}).await?;
engine.start_run("demo", StartRun {
    request_id: "request-1".into(), prompt: "/chain".into(),
}).await?;
let state = engine.session("demo").await?;
let events = engine.events("demo", 0, 100)?;
# Ok(())
# }
```

`agent_sdk::scheduler` 公开 M27 的受限子任务调度器；嵌入应用可自行组装执行环境并调度子 Runtime。当前 HTTP v1 不开放客户端自行创建调度环境、增加工具或改变宿主权限的接口。

## 启动服务

先建立独立的私有宿主目录。下面文件不能位于任何允许模型写入的工作区：

```toml
# /private/ex-agent/service.toml
listen = "127.0.0.1:8128"
bearer_token_env = "EX_AGENT_SERVICE_TOKEN"

[engine]
state_dir = "/private/ex-agent/state"
engine_config = "/private/ex-agent/models.toml"
allowed_workspaces = ["/projects/example"]
allowed_profiles = ["coding", "office", "basic"]
allowed_connections = ["openai"]
allowed_workers = []
runtime_roots = []
max_concurrent_runs = 4
max_loaded_sessions = 256
max_prompt_bytes = 262144
```

模型配置沿用 `config.example.toml` 的结构和各厂商原始 HTTP/SSE 适配器。省略 `engine_config` 时只提供确定性的 `mock`；`allowed_connections` 必须与实际宿主配置匹配。Bearer token 通过指定环境变量提供，要求 32–4096 个无空白可见 ASCII 字符；应使用随机高熵值，不能提交到仓库或命令日志。

```sh
cargo run --locked -p agent-service -- --config /private/ex-agent/service.toml
```

服务仅绑定 loopback。跨机器客户端通过宿主部署的 TLS 反向代理连接；API 本身仍验证 Bearer。没有自动 TLS、OAuth、用户注册、租户隔离或浏览器 CORS。一个 Bearer 代表明确的宿主调用者；不能把这个凭据公开给不可信网页。

宿主允许的工作区必须是完整、已经存在的 canonical 路径，API 请求必须精确匹配，不接受“父目录之下任意子目录”的隐式授权。所有状态、模型配置及服务配置均在工作区外。`allowed_profiles`、`allowed_connections`、`allowed_workers` 只允许选择预先配置项；请求不能注入工具、环境变量、运行时配置或新 endpoint。

## 端点

所有请求（包括 health）使用 `Authorization: Bearer …`。POST 使用 `Content-Type: application/json`，请求体字段严格验证。

| 方法与路径 | 请求与含义 |
|---|---|
| `GET /v1/health` | `{ "api_version": 1 }` |
| `POST /v1/sessions` | `{id, workspace: string|null, profile, connection, worker?: string|null}`；同 ID 同配置返回已有会话，配置不同返回 409 |
| `GET /v1/sessions/{id}` | 查询会话状态、当前 request/run 身份、报告、待审批动作及清理确认 |
| `POST /v1/sessions/{id}/runs` | `{request_id,prompt}`；先持久化请求再启动现有 Runtime |
| `GET /v1/sessions/{id}/events?after=0&limit=100` | SQLite 原始 RuntimeEvent 分页，不删除或静默压缩；limit 范围 1–1000 |
| `POST /v1/sessions/{id}/approve` | `{request_id,fingerprint}`；只批准当前精确动作并继续同一 run |
| `POST /v1/sessions/{id}/deny` | `{request_id,fingerprint}`；拒绝当前待执行动作，安全终止任务 |
| `POST /v1/sessions/{id}/cancel` | `{request_id}`；请求取消，调用者必须继续读取状态确认实际停止 |
| `POST /v1/sessions/{id}/resume` | `{request_id}`；显式继续已记录 checkpoint；没有 checkpoint、待审批或未知副作用则拒绝 |

会话 ID 和 request ID 为 1–128 个 ASCII 字母、数字、`_`、`-`。用户提示词上限由宿主配置。HTTP 限制为 16 KiB 请求头、1 MiB 请求体、8 MiB 响应、64 个并发连接；响应过大返回 413，应减小事件页。服务不支持 chunked 请求、HTTP 管线化、重复请求头、Expect 或 Origin；每个响应关闭连接。请求读取和处理有界。此实现是明确的小型 JSON HTTP 服务，不宣称任意 HTTP 扩展兼容。

### 状态数据

```json
{
  "id": "pilot-89b8",
  "state": "waiting_approval",
  "request_id": "run-1",
  "run_id": 1,
  "report": {"session_id": "pilot-89b8", "run_id": 1, "status": "stopped", "reason": "approval_required"},
  "pending": {
    "fingerprint": "完整 SHA-256 动作指纹",
    "tool_name": "file_write",
    "arguments": {"path": "result.txt", "content": "example"},
    "environment_id": "绑定的实际执行环境",
    "workspace": "/projects/example"
  },
  "cleanup_confirmed": true
}
```

示例 `report` 为简写，实际返回完整 `RunReport`。`state` 为 `idle`、`running`、`waiting_approval`、`completed`、`failed`、`cancelled`、`unknown`。`cleanup_confirmed` 只在本地运行 future 已返回且没有未解决受限副作用时成立；发送取消、断线、到期或模型报告结束本身都不能证明清理完成。等待审批没有已派发操作，因而可以为 true，但它仍不是任务完成状态。

`SessionView.run_id` 是当前 `request_id` 在 durable admission 中登记的预期 Runtime run 身份，尚无请求时为 `null`。它在第一条 Runtime checkpoint 或事件之前就存在；审批、取消、恢复和进程重启不会把它换成上一轮报告的身份，也不能据此认定任务已开始或副作用已发生。新请求和显式继续进入 `running` 时立即清除 `report`；非空报告必须同时匹配 view 的 `id` 与 `run_id`。历史事件仍完整保留，客户端展示当前任务结果时应按这两个字段过滤，不能把所有历史工具输出或上一轮 `final_answer` 当作当前结果。状态与事件分页分别读取，暂时未收到该 run 的事件时应等待同步。

`run_id` 是 API v1 的增量字段；Rust DTO 用 serde default 兼容旧响应。连接尚无此字段的旧服务时，客户端只能对已经返回的终态报告做保守展示，不应由最新事件猜测 `request_id` 与 run 的关联。RunReceipt 和只读 RequestRecord 的字段保持不变，`request_id` 仍用于幂等 admission 及精确控制。

独立业务验收继续由 `agent-profiles::verify_task` / 宿主 TaskContract 完成。HTTP 的 `completed` 表示 Runtime 已结束，不能代替业务合同、真实模型质量或办公内容准确性验收。

## 幂等、重启与未知结果

创建会话不会重置已有历史。`request_id` 与该会话中的原提示词永久关联：重复相同请求返回已有 receipt，不重复派发；换提示词返回 409。请求 admission 记录写入 SQLite 后才执行，因此“服务在发送成功响应前崩溃”也不需要猜测是否应该再次派发。多轮会话使用新的 request_id。

SDK 保存每次 exact approval/deny 的指纹决定，重复相同决定不会批准其他动作；同一指纹的相反决定拒绝。批准不授权任何后续工具调用。

重启会打开原 Runtime checkpoint、冻结 ProfilePlan 和 journal，不自动开始任务。正常完成记录可直接查询；待审批返回原动作；执行期间崩溃的未完成请求返回 `unknown`。即使 admission 已写入而第一条 Runtime checkpoint 尚未写入，也不会自动重投原 prompt；连续重启仍保留该 `run_id`、`unknown` 和未确认清理状态，不退回空闲或暴露上一轮报告。安全 checkpoint 可由宿主明确调用 `/resume`；Core 对未知副作用继续拒绝重放。当前没有通用“人工宣告成功”或绕过 journal 的 reconciliation 接口。

SQLite 同时保存 request admission 和原 Runtime 事件/执行 journal，但它们是有明确顺序的独立提交，不宣称与外部系统构成分布式事务。恢复会比猜测更保守。冻结宿主配置摘要变更后，旧会话拒绝换配置继续，应使用原配置或新会话。

## Rust HTTP 客户端与事件订阅

`agent_sdk::Client::new(endpoint, token, allow_insecure_loopback)` 默认要求 HTTPS，loopback HTTP 必须显式开启。客户端不采用环境代理、不跟随重定向、不自动重试有副作用请求，响应体有界，认证 Header 标记敏感。传输错误返回 `transport_unknown`；调用者应查询原 session/request_id。

`Client::subscribe(session_id, after_sequence)` 返回 `EventFeed`。`recv(cancellation)` 按持久化 cursor 拉取有界页，检查连续 sequence 和 session 身份；没有事件时等待，不使用无界队列。客户端掉线后可以从 `cursor()` 恢复。它是基于 cursor 的订阅，不使用 SSE，也不把断线解释为执行停止。

## Remote Worker

模型配置可以包含 named workers：

```toml
[workers.build]
endpoint = "https://worker.example.invalid/"
bearer_token_env = "EX_AGENT_BUILD_WORKER_TOKEN"
allow_insecure_loopback = false
request_timeout_ms = 180000
```

CLI 使用 `--worker build`；API 宿主另把 `build` 放入 `allowed_workers`，创建请求选择 `worker: "build"` 并令 `workspace: null`。Worker 固定自身的工作区，控制端不会打开同名本机路径。Coding/Office 使用宿主角色与工具集合，不加载本机 AGENTS/Skill/参考文件；显式本地引用请求拒绝。每次远程调用都经过同一 exact approval。远程 environment 绑定 endpoint、worker 配置与实际凭据摘要，原审批不可跨环境复用。SDK 的公共 `agent-host::Application.remote_worker` 可查询执行记录和校验传输产物。

## 验证范围

本批测试通过真实本机 HTTP 服务、SDK 客户端、SQLite 和 fixture model 验证 API 契约、身份校验、幂等 admission、单宿主锁、重启事件查询、取消和精确审批。真实厂商 API 的认证、模型能力与任务成功率仍须单独运行 live 验收，fixture 结果不冒充这些证据。


## M31–M36：独立 EX Agent Web 与多端会话

独立客户端直接使用本仓库的 `ex-agent-service`，无需 EX Pilot。原有 Bearer `/v1` 行为保持不变，
包括拒绝浏览器 Origin。新增 Web facade 仅在宿主显式配置时启用；它与 CLI/SDK 使用同一个
Engine、SQLite admission、原始事件与精确审批，不建立另一套 Agent Loop。

### 安全的发现与回执读取

以下新增端点同时用于 Bearer API 和已认证的浏览器 facade：

| 方法与路径（Bearer） | 返回或请求 |
|---|---|
| `GET /v1/catalog` | `{product,version,connections:[{id,provider,model}],profiles,workspaces,workers,max_prompt_bytes}` |
| `GET /v1/sessions?after=&limit=50` | `{sessions:[{config,view,last_prompt,event_cursor,metadata}],next_cursor,has_more}`；按会话 ID 排序，limit 为 1–100 |
| `GET /v1/sessions/{id}/requests/{request_id}` | 已持久化 admission 的 `{session_id,request_id,prompt,admitted:true}` |
| `GET /v1/sessions/{id}/metadata` | `{title,archived,revision}` |
| `POST /v1/sessions/{id}/metadata` | `{title,archived,expected_revision}`；返回新 metadata，旧 revision 返回 409 |

catalog 只包含宿主已有允许项的显示信息，不暴露模型密钥、HTTP endpoint、凭据环境变量或任意配置编辑权限。
session index 的 `last_prompt` 是最多 240 个 Unicode 字符的预览；完整原文由原始 `user_message`
事件及 request receipt 提供。索引查询不组装所有 Runtime，也不占用 loaded-session 槽位。
未加载会话的索引不声明 cleanup 已确认、不返回可审批动作；前一进程记录为 running 的会话在索引中显示
unknown，打开会话后再读取准确恢复状态。索引中的 `view.run_id` 同样来自当前 admission，仅附带与其 session/run 身份一致的报告。

metadata 保存在独立的 `sdk_session_metadata` 表，旧会话默认 `title:null, archived:false, revision:0`。
标题修剪两侧空白，最多 120 个 Unicode 字符且不能含控制字符。归档仅影响呈现，不取消任务、
删除历史或改变执行权限。修改通过 SQLite 事务比较 revision；其他设备先保存时必须刷新后重新审阅。

receipt 是只读查询：找到时只能证明准确请求已 admission；404 **不能**证明一个仍在途的 POST 未执行。
客户端在超时或丢失响应后保留原 session、request ID 和 prompt，以 GET 核对，不自动再次 POST。
多端共享持久化的会话及事件序列；连接中断、手机退到后台与实际运行终态仍是不同状态。

### 开启 Web

在原有私有 service.toml 中增加：

```toml
[browser]
origin = "https://agent.example.com"
assets = "/opt/ex-agent/web"
```

`origin` 必须为没有账号、路径、query 或 fragment 的规范 origin。远程要求 HTTPS；
本机开发只允许显式的 numeric-loopback HTTP。服务仍只监听 loopback，反向代理必须保留该准确 Host。
Web 静态目录与服务/模型配置都必须在任何模型可写工作区之外。

静态白名单只开放 `/`、`/index.html`、`/app.js`、`/domain.js`、`/markdown.js`、
`/i18n.js`、`/styles.css` 和 `/icon.svg`。这些文件放在显式 assets 目录；请求不能读取目录中的
其他文件，也不能通过符号链接越过该目录。每个文件最多 2 MiB，响应包含 CSP、no-store、
nosniff 和 no-referrer；没有任意路径 SPA fallback 或 CORS。

| 浏览器端点 | 行为 |
|---|---|
| `GET /api/bootstrap` | `{product,version,api_version:1,authenticated,csrf_token}`；未登录时 csrf_token 为 null |
| `POST /api/auth` | `{token}`；宿主访问令牌换取 HttpOnly、SameSite=Strict、host-only cookie；HTTPS 时添加 Secure |
| `POST /api/logout` | 空对象 `{}`，销毁当前浏览器会话，清除 cookie |
| `/api/v1/...` | 同上 `/v1/...` 的 DTO/执行语义，改为 cookie 认证 |

普通浏览器 POST 必须带配置中的准确 `Origin`；登录后的 POST 还必须带当前 bootstrap 返回的
`X-EX-Agent-CSRF`。错误 Host、Origin、跨站 Fetch Metadata、重复 cookie 和混用 Bearer 均拒绝。
模型凭据留在宿主；浏览器登录框输入的是宿主访问令牌，客户端不把它持久保存在 localStorage 或 URL。

浏览器会话最多 64 个，最长 12 小时，保存在该宿主进程内；宿主重启后重新登录，任务和历史不会重置。
每分钟八次错误令牌后暂时拒绝继续登录。退出一个客户端不会撤销其他已登录客户端。
这是单宿主、同一信任调用者的访问模型，没有新增多租户或设备角色委派。

### 独立桌面宿主协议

桌面应用从自己的安装资源启动本仓库服务，不启动或依赖 EX Pilot：

```text
ex-agent-service --desktop --data-dir ABSOLUTE_PRIVATE_DIR --assets ABSOLUTE_WEB_DIR
```

父进程生成高熵 `EX_AGENT_DESKTOP_BOOTSTRAP` 环境值，保留 stdin 管道。服务读取后立即移除该环境值，
绑定 `127.0.0.1:0`，并仅向私有 stdout 管道输出：

```text
EX_AGENT_DESKTOP_READY={"port":12345,"pid":6789}
```

端口由实际 listener 分配，stdout 不包含认证值。父进程用原生 HTTP 客户端向准确 loopback origin
的 `POST /api/desktop-bootstrap` 发送空对象与 `X-EX-Agent-Bootstrap` header。
nonce 在 60 秒内仅可交换一次，返回的 HttpOnly cookie 由原生 WebView cookie API 注入。
nonce、cookie 和模型凭据不进入 URL 或 JavaScript bridge。

私有目录中可存在 `desktop.toml`，其 `[engine]` 沿用 EngineOptions 的宿主允许项；
引擎状态位置固定为该目录下的 `state`。未配置时仅启用 basic/mock，属于明确的离线演示，
不会假装连接真实模型。配置文件和 assets 同样禁止位于允许模型写入的工作区中。

stdin EOF 与 Ctrl-C 都请求停止接收新请求，再通过原 Engine 的取消/清理流程等待最多 30 秒。
未知副作用或清理超时返回非零退出，父进程不能把进程消失、断线或发送取消本身当成任务成功。
桌面窗口退出会关闭其拥有的本地服务；连接独立远程宿主的 Web/移动客户端退出不主动取消宿主任务。

## M54–M55：推理档位与只读能力清单

\`[connections.<id>]\` 可为 OpenAI Responses 指定 \`reasoning_effort = "high"\` 等该模型实际接受的档位。宿主可为同一模型配置多个允许连接。无配置不发送 reasoning 字段；其他 provider 不接受此设置。会话创建仍绑定连接 ID。

\`GET /v1/catalog\` 新增可选 \`connections[].reasoning_effort\` 与 \`capability_config\`；后者提供已允许角色的工具选择、配置 Skill ID 和 MCP ID/transport/service_enabled。不会返回端点、命令、凭据或技能原文。

\`GET /v1/sessions/{id}/capabilities\`（浏览器同源 \`/api/v1/...\`）返回 session_id、status、profile、worker、tools、loaded_skills、loaded_source_count。Rust Client 对应 \`session_capabilities(id)\`。status 是 loaded、unloaded 或 configuration_mismatch；GET 只检查已加载 Application，不主动装配会话、启动进程、连接服务或恢复执行。工具 effect、parallel_safe 和 selected 是宿主元数据，不代表具体调用已授权。SDK 当前没有启用 MCP 执行，连接及配置仍由宿主管理；原有审批 API 不变。旧服务无此字段或接口时客户端明确显示未提供。

ContextPrepared event v2 可选 planning_window_tokens 与 reserved_output_tokens 表示实际规划配置；旧事件仍可读。此估算不等于供应商精确分词计数或实际最大窗口。
