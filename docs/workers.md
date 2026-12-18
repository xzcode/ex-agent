# M26：本地与远程执行 Worker

`agent-worker` 把既有 `ToolExecutor` 接到另一个受支持环境。它不调用模型，不复制 Agent Loop，也不把控制器的本地文件权限误当作远程隔离。控制器仍负责 Runtime、模型适配、会话、审批和工具反馈；Worker 负责固定工作区内的实际文件与进程执行以及自己的持久化记录。

## 运行独立 Worker

在 Linux 执行主机准备一个工作区和独立的私有状态目录。配置文件本身须位于工作区之外，内容如下：

```json
{
  "worker_id": "build-linux",
  "workspace": "/projects/task",
  "state_dir": "/private/ex-agent-worker/build-linux",
  "allowed_tools": [
    "file_read", "file_list", "file_search", "file_write", "file_patch",
    "file_diff", "shell_run", "git_status", "git_diff", "artifact_put"
  ],
  "readonly_runtime_paths": []
}
```

`allowed_tools` 必须明确列出实际已注册的唯一名称。还可选择 `add`、`multiply`、`uppercase`、`office_write_report` 和 `office_write_csv`。选择 Shell/Git 需要完整 Linux namespace/chroot/seccomp 探测实际成功；文件操作仍使用 pinned dirfd/openat2。没有普通宿主执行 fallback。

通过宿主的秘密管理方式设置 `EX_AGENT_WORKER_TOKEN`，至少 32 字节。程序不把 token 放入配置、stdout、模型上下文或执行记录。然后运行：

```sh
cargo run --locked -p agent-worker --bin ex-agent-worker -- \
  --config /private/worker.json \
  --listen 127.0.0.1:7812 \
  --token-env EX_AGENT_WORKER_TOKEN
```

启动输出只有协议、监听地址、worker/environment 身份和隔离状态。HTTP listener 仅接受 loopback 地址。跨主机使用带证书验证的 HTTPS 反向代理，或已认证的 SSH 本地转发；不要将这个明文 listener 绑定公网。反向代理需要原样转发 Authorization，并禁止记录请求头或包含私有参数的请求正文。

控制器的 `RemoteConfig` 示例：

```toml
[workers.build_linux]
endpoint = "https://worker.example.com/"
bearer_token_env = "EX_AGENT_BUILD_WORKER_TOKEN"
allow_insecure_loopback = false
request_timeout_ms = 180000
```

SSH 转发可使用明确开启的 `http://127.0.0.1:PORT/`。默认要求 HTTPS、证书验证；不跟随 HTTP redirects、不继承 ambient proxy。`RemoteConfig::validate()` 不读取凭据、不发网络请求，可用于 `--check-config`。

## 嵌入宿主

```rust,ignore
let remote = RemoteWorker::connect(config).await?;
let approvals = Arc::new(ApprovalStore::new());
let executor = remote.executor();
let policy = remote.policy(approvals.clone())?;
// 组装既有 Runtime：environment_id = remote.environment_id()；workspace = None。
// snapshot/prepare -> 宿主展示具体动作 -> approvals.grant -> 原 Runtime 继续。
```

本地 `LocalWorker::executor()` 返回同一套真实工具，`policy(approvals)` 返回绑定本地 workspace 和实际执行边界的策略。它的本地环境为 `description().environment_id`，Runtime workspace 使用 `description().workspace`。嵌入宿主应继续将 Runtime 连接到 `SessionStore`，保留本地任务审计与恢复。远程 Runtime 使用独立环境和 `workspace=None`，因为远程绝对路径不能通过控制器的本地文件系统进行约束。

两个模式工具参数保持一致，例如 `file_write {path,content,expected_sha256}`。环境改变后 fingerprint 必须改变，旧批准不会迁移。远程目录保留工具名和输入 schema，但所有代理工具统一声明 SideEffect、顺序执行并要求精确审批。即便远端原操作是只读，发送到另一个主机仍由宿主明确授权。

## 两侧分别执行权限检查

1. 控制器取得经过认证的 worker 目录，冻结 descriptor/schema/revision。目录不能自动激活工具。
2. 控制器按 active set 准备动作，Network requirement 绑定确切 endpoint；host policy 校验 remote environment、完整描述符、参数和实际批准的 fingerprint。
3. Worker 验证 bearer、协议、环境、原始调用与 prepared action 一致性、批准有效期和 fingerprint。
4. Worker 从自己的 Registry 重新准备真实本地动作，检查固定 workspace、允许工具和真实隔离能力。它不会信任控制器上传的本地 capability 列表。
5. Worker 持久化远程请求及本地 prepared intent，在派发前持久化二次授权，随后执行并保存完整 outcome。

Bearer 表示受信宿主控制器的身份；不是提供给模型的工具参数。拥有这个 bearer 的宿主可以提交该 Worker 配置范围内的精确批准，因此应对每个信任范围使用独立 Worker 和 token。本版不是多租户 RBAC 服务，也不支持 OAuth。

Worker configuration digest 同时绑定协议、worker ID、canonical workspace、完整工具目录、只读运行时路径和实际 bearer 值；公开的环境身份仅包含最终摘要，不暴露独立 token 摘要或原文。控制器环境进一步绑定 endpoint。另有独立 `resource_id` 绑定机器与实际工作区目录身份，不包含 worker 名称、token 或 endpoint；SDK 和 scheduler 应用它为同一个工作区的不同别名建立相同资源互斥。同名环境变量更换值后不能沿用原批准；更换配置或 token 时必须选择新状态目录，旧记录保留只读审计用途。

## 持久化、断线与取消

Worker 状态目录由当前用户拥有并要求 0700，SQLite、lock 及 sidecar 要求 0600、单硬链接、非符号链接；状态目录不能位于工作区内，也不能经只读 runtime mounts 暴露。SQLite 使用 WAL、`synchronous=FULL`，进程文件锁保证同一状态目录不会被两个 Worker 同时占有。

每个任务由 exact action fingerprint 标识：

- **Accepted**：已持久化意图，尚未进入实际派发。
- **Running**：本地授权已持久化，可能已经执行。
- **Completed**：已保存明确 outcome；它可以是 Succeeded、Failed、Denied 或确定未派发的 Cancelled。
- **Unknown**：副作用可能发生，不能重跑来“确认”。

同一个 fingerprint 再次提交只返回已有记录。成功结果不会重做，Unknown 也不会变成新的执行。进程重启将残留 Accepted/Running 转为 Unknown 并保留记录。网络写入、请求响应或状态拉取失败后，客户端返回 Unknown，不自动重发 POST；宿主可用 `query(fingerprint)` 只读查询已有结果。当前 Runtime 的 unknown checkpoint 不会因为查询成功而偷偷被改写，后续处理必须明确核对已有结果。

`cancel(fingerprint)` 请求取消后可继续查询；取消请求送达本身不代表远端已经停止或回滚。客户端 future 被丢弃时会尽力发送取消，无法建立确定结果时仍为 Unknown。隔离进程沿用原执行器的进程组清理和 parent-death 行为。Worker 同一工作区的任务顺序运行，最多 32 个在途任务、64 个 HTTP 处理连接；这是服务背压，历史任务数不限。

## 产物

`artifact(path,max_bytes)` 在认证后通过同一 pinned Workspace 读取真实字节，要求该 Worker 启用了 `file_read`。返回 `Artifact { environment_id, path, sha256, bytes }`，客户端再次计算 SHA-256，不自动打开任何 URI。单产物最多 1 MiB。

上传使用正式工具 `artifact_put`，参数为相对路径、JSON 字节数组、内容 SHA-256，以及替换时必须提供的旧 `expected_sha256`。它与普通文件写入走相同审批、原子写入、工作区边界和执行 journal。该格式便于验证小型二进制产物；不声称支持无界文件流或大文件续传。

## HTTP v1

所有路由都要求 `Authorization: Bearer …`，每个连接只处理一次 HTTP/1.1 请求，拒绝重复头、Transfer-Encoding、超限 header/body 和不支持的 framing。请求、响应最多 24 MiB；不提供 CORS 或 cookie 登录。

| 方法和路径 | 行为 |
|---|---|
| `GET /v1/description` | 返回固定目录、环境与隔离状态 |
| `POST /v1/execute` | 校验 exact approved action，持久化并返回执行记录 |
| `GET /v1/executions/{fingerprint}` | 只读查询记录，未发现为 404 |
| `POST /v1/executions/{fingerprint}/cancel` | 请求取消，返回当前记录 |
| `POST /v1/artifact` | 按 `{path,max_bytes}` 读取产物 |

## 验收证据

`cargo test -p agent-worker --locked` 包含六项集成验收，无跳过：

- 同一文件任务在两个不同实际工作区，通过本地执行与真实 HTTP Worker 完成；下载比对 SHA-256，二进制上传/取回，重复 action 不执行第二遍。
- 错 token、缺批准、篡改参数、错误环境、未启用工具、越界写入和越界产物读取被拒绝。
- 真实隔离 Shell 写入文件，宿主 `/etc/shadow` 不可见；运行后取消进入 Unknown，后续修改未发生。
- 私有状态、独占进程锁、重开一致性及实际凭据变化绑定。
- 纯配置检查不访问秘密或网络，拒绝明文远程地址和含用户信息、查询参数的 endpoint。
- 启动真正 `ex-agent-worker` 子进程，派发真实副作用后 SIGKILL，再用同端口同配置重开；旧任务保持 Unknown，重复请求不重放，文件只保留一次已发生的修改。

测试使用 loopback 网络和同一宿主上的两个独立受限工作区；并未把这一证据描述成跨互联网生产部署或真实模型任务成功率。支持的执行端仍为 Linux；macOS/Windows 可作为远程控制器，不能因能编译就宣称本地隔离已实现。
