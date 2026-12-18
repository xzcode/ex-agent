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
| `GET /v1/sessions/{id}` | 查询会话状态、当前请求、报告、待审批动作及清理确认 |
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
  "report": {"status": "stopped", "reason": "approval_required"},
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

独立业务验收继续由 `agent-profiles::verify_task` / 宿主 TaskContract 完成。HTTP 的 `completed` 表示 Runtime 已结束，不能代替业务合同、真实模型质量或办公内容准确性验收。

## 幂等、重启与未知结果

创建会话不会重置已有历史。`request_id` 与该会话中的原提示词永久关联：重复相同请求返回已有 receipt，不重复派发；换提示词返回 409。请求 admission 记录写入 SQLite 后才执行，因此“服务在发送成功响应前崩溃”也不需要猜测是否应该再次派发。多轮会话使用新的 request_id。

SDK 保存每次 exact approval/deny 的指纹决定，重复相同决定不会批准其他动作；同一指纹的相反决定拒绝。批准不授权任何后续工具调用。

重启会打开原 Runtime checkpoint、冻结 ProfilePlan 和 journal，不自动开始任务。正常完成记录可直接查询；待审批返回原动作；执行期间崩溃的未完成请求返回 `unknown`。即使 admission 已写入而第一条 Runtime checkpoint 尚未写入，也不会自动重投原 prompt。安全 checkpoint 可由宿主明确调用 `/resume`；Core 对未知副作用继续拒绝重放。当前没有通用“人工宣告成功”或绕过 journal 的 reconciliation 接口。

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
