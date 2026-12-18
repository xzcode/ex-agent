# M23：原生 MCP Client 与统一工具执行链

`agent-mcp` 手写 JSON-RPC、stdio framing、Streamable HTTP 和生命周期，使用 `reqwest`/Tokio 等通用基础库，**没有使用 MCP SDK 或 Agent 框架**。服务端工具先进入现有 `ToolRegistry`，随后经过与本地工具相同的 `prepare → policy → intent → execute → result/unknown` 路径。

## 1. 版本边界

本模块固定支持 **MCP `2025-11-25`** 的初始化协议及 Streamable HTTP。它不是“最新版全兼容客户端”。服务端协商出其他版本会拒绝连接；不能省略初始化，把不同代际的字段拼在一起。

本文协议依据均为官方的固定版本页面：

- [Lifecycle / 初始化和版本协商](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)
- [Transports / stdio 与 Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)
- [Tools / schema、分页和工具结果](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)

连接依次发送 `initialize`、校验返回的版本与 capabilities、发送 `notifications/initialized`，之后才允许 `tools/list` 和工具执行。客户端声明的能力为 `{}`；必须看到服务端 `tools` capability。服务端的 `instructions` 不会加入系统指令，也不产生任何授权。

服务端的 `serverInfo` 和 capabilities 可供宿主显示，但属于不可信元数据。客户端只接受有界、严格的 JSON-RPC 2.0 对象：拒绝 batch、重复 JSON key、错误关联 ID、同时出现 result/error、无效 UTF-8 和越界消息。

## 2. MCP 如何进入已有 Runtime

LLM 仍然接收普通的 `ToolDefinition`，并产生普通 `ToolCall`。MCP Client 是宿主中的协议适配器，负责发现、连接和转换，LLM 不直接持有服务端连接或凭据。

```mermaid
flowchart TD
    H["宿主配置服务器"] --> C["MCP Client：初始化和发现"]
    C --> R["ToolRegistry：命名空间与版本快照"]
    M["模型 ToolCall"] --> R
    R --> P["Policy：精确 action 审批"]
    P --> J["Runtime：先保存 intent"]
    J --> C
    C --> O["工具结果或 unknown"]
    O --> M
```

主要公开 API：

| API | 宿主责任与效果 |
|---|---|
| `McpClient::connect_http(config, &cancel)` | 宿主已经选定并允许连接这个精确 endpoint；建立有界初始化会话 |
| `McpClient::connect_stdio(config, executor, &cancel)` | 宿主已经允许启动这个配置中的服务器；通过 `LocalExecutor` 的真实隔离后端启动 |
| `client.list_tools(&cancel)` | 收集有界分页目录；只发现，不授权、不激活 |
| `client.register_tools(&registry, &cancel)` | 预检全部 schema，按稳定别名顺序注册；返回 `McpRegistration` |
| `registration.names()` / `alias_for(original)` | 供宿主选择 active tools，保留别名与原名映射 |
| `registration.boundary()` | 将确切 descriptor、服务器配置和实际适配器绑定给 policy |
| `client.network_origin()` | 返回 HTTP 的精确 scheme/host/port，供宿主配置 policy 的网络范围 |
| `client.close()` | 关闭 stdio 子进程或尝试 DELETE HTTP session |

`call_tool` 没有作为公开旁路 API 暴露；正常执行入口是注册后的 `NativeTool`。完整闭环可参考 `crates/agent-mcp/tests/http_runtime.rs` 的 Runtime 测试。

工具别名是 `mcp_<server前缀>_<tool前缀>_<hash>`；哈希使用完整 server ID 与原始工具名，展示前缀被截断也不会因此相互覆盖。注册按稳定别名排序，宿主还应按稳定 server ID 顺序连接和导入。这保证配置和目录相同时，跨进程重建的注册 revision 顺序保持一致。

descriptor 包含完整工具元数据的摘要，既绑定 inputSchema，也绑定 outputSchema、description、annotations 等已接受字段。因此服务端修改 schema 后，旧 pending action 的快照会明确失效。已观察到 `notifications/tools/list_changed` 也会撤销旧导入的可执行性，需要宿主显式重新导入。

## 3. 两种 transport

### stdio：常驻、隔离的子进程

每个 JSON-RPC 对象使用一行 UTF-8 JSON，末尾 `\n`。字符串内部的换行需要 JSON 转义。读取器在分配前检查长度，不使用会先无限累积的 `read_line`/`read_until`。

服务器只能由 `agent-executor-local::LocalExecutor::spawn_stdio` 启动。本模块不会在隔离不可用时退回宿主直接执行。子进程看到 `/workspace`，由本地执行器提供 mount/user/network/IPC/PID namespace、chroot、能力移除和 seccomp。标准输入、输出是管道；stderr 持续排空但不进入模型或日志。这里的 stdio 不是 PTY。

传给 `connect_stdio` 的本地执行器会绑定 canonical workspace。每次工具执行的 context 必须匹配；换一个 workspace 不能复用原 action 的授权。服务器终止或请求取消时，生命周期 guard 终止其进程组，而不只丢弃一个 Rust future。

**启动服务器本身就会运行进程，因此启动是宿主对可信服务器配置作出的授权动作。** 它与某次工具调用的审批是两件事。隔离限制宿主资源访问，但不是对服务器逻辑无害的证明；配置一个服务器时必须理解其 workspace 能力。stdio 的网络被本地执行器关闭，不自动继承宿主环境变量或模型服务凭据。

一个 `McpServerConfig` 的 JSON 示例（嵌入应用配置时，由宿主决定外层结构）：

```json
{
  "server_id": "workspace_tools",
  "transport": {
    "type": "stdio",
    "program": "/usr/bin/python3",
    "args": ["-u", "/workspace/server.py"],
    "env_vars": []
  },
  "limits": {
    "timeout_ms": 30000,
    "max_message_bytes": 1048576,
    "max_response_bytes": 8388608,
    "max_tools": 256,
    "max_pages": 32,
    "max_notifications": 128
  }
}
```

`env_vars` 只保存明确选择的变量名，在连接时读取值；`PATH`、`HOME`、`LD_*`、`DYLD_*`、`BASH_ENV` 等加载或启动配置变量会被拒绝。程序路径必须绝对，参数不经过 shell 拼接。

### Streamable HTTP：JSON 或 SSE 返回

所有请求发往配置中的固定 endpoint，使用 POST、`Accept: application/json, text/event-stream` 和固定的 `MCP-Protocol-Version`。请求响应可以是一份 `application/json` JSON-RPC 对象，也可以是一条 SSE 流。通知及对服务端请求的回复要求 HTTP 202 且 body 为空。

SSE 的 `data:` 内部装的是 JSON-RPC 消息。传输分片、UTF-8 分片和多行 data 由已有 `SseDecoder` 重组；这和模型供应商定义的 `delta`、`done`、`completed` 不是同一个层次。客户端接受空的 priming event，处理有界服务端通知，并用 JSON-RPC `id` 找到本次响应。服务端 `ping` 可回答，未声明的 roots/sampling 等请求返回 `-32601`，不会获得宿主能力。

初始化可以给出 `Mcp-Session-Id`；它仅保存在内存，在后续请求带回。session 格式、长度和后续变更会校验。404 使连接失效，要求宿主重新连接，**不会为了恢复 session 而重新发送一个工具调用**。close 时可以 DELETE session；405 表示服务端不支持显式终止。

HTTP 配置示例：

```json
{
  "server_id": "inventory",
  "transport": {
    "type": "http",
    "url": "https://inventory.example.invalid/mcp",
    "bearer_token_env": "INVENTORY_MCP_TOKEN",
    "allow_insecure_loopback": false
  }
}
```

凭据来自这个 endpoint 配置明确指定的环境变量，不回退读取 `OPENAI_API_KEY`、其他服务器 token 或通用默认密钥。URL 禁止 userinfo、query 和 fragment，以减少秘密出现在配置、错误和审批记录中的机会。默认要求 HTTPS，并保留证书验证；HTTP 仅可在显式开启后用于 loopback 测试。禁止 redirects，也不自动采用 ambient HTTP proxy 环境配置。诊断文本不回显 Authorization、session 或服务端错误消息。

远程边界控制的是“向这个配置中的服务调用这个工具”；它不能隔离远端服务器自己的文件或网络。因此审批远程 MCP 工具意味着将这次精确请求交给该服务，不能把本地 sandbox 的保证延伸到远端机器。

## 4. 工具与 schema 不是授权

所有 MCP 工具强制 `ToolEffect::SideEffect`、`parallel_safe = false`。即使服务器宣称 `readOnlyHint: true`、`idempotentHint: true`，或 description 写“已获批准”，也不改变权限。

每次执行声明：

```text
Mcp { server_id, configuration_digest, tool_name }
Network { exact endpoint URL }   // 仅 HTTP
```

policy 必须绑定返回的 `ExecutionBoundary`，HTTP 还需要精确 origin 在宿主范围内；这些仍不代表 action 已获批准。`PreparedToolCall` 的参数、descriptor revision、requirements、active snapshot、environment、workspace 与执行 IDs 一起组成 action fingerprint，随后由可信宿主提供审批。修改参数、配置摘要、工具身份或 workspace 都无法沿用旧批准。

最终 `configuration_digest` 使用独立域标记，将公开配置、实际 workspace 和连接时实际解析的凭据/显式环境值共同绑定。同一个环境变量名换了 token 或值，新连接也不能复用旧 action fingerprint；记录中只出现最终配置摘要，不出现秘密原文或独立 token 摘要。

导入前使用 `agent-tools::SchemaValidator` 的离线 JSON Schema 子集预检整个目录，运行前验证参数；不解析远程 `$ref`，不因 schema 下载文件或访问网络。服务端 outputSchema 也预检；成功响应需要存在且匹配 `structuredContent`。不支持的 schema 会阻止导入，而不是把工具悄悄降级为无验证函数。

工具内容可以包含 text/image/audio/resource_link/resource。客户端保留有界 JSON 内容，不自动跟随 URI，不加载资源，也不执行文本中的指令。`structuredContent` 必须是对象。`isError: true` 会成为失败的 `ToolResult`，同时保留服务器的结构化错误内容供模型处理；“服务器报告失败”不代表它已经回滚了所有外部修改。

## 5. 取消、超时与结果未知

请求使用唯一字符串 ID，一条连接只处理一个在途请求。所有 RPC 都有超时，并限制消息、总响应、工具数、分页数、cursor 和服务端通知数。队列中尚未发送时取消，可以确定没有派发；发送后发生 timeout、断线、解析错误、非法结果 schema 或外层 future 被丢弃，会保守报告 `Unknown`。

HTTP 在能够发送时尽力发 `notifications/cancelled`；这不等于远端已经取消或回滚。stdio 终止隔离子进程组。失去可靠关联的连接被标记不可用，后续旧工具导入拒绝执行。没有请求自动重试、HTTP 重定向重发、SSE 恢复重发或工具隐式重放。

JSON-RPC `-32601` / `-32602` 作为明确的 method/arguments 拒绝处理；其他服务端错误保守标记 Unknown，因为内部错误不能证明副作用没有发生。Runtime 在执行前写 intent，并保留 unknown 阻止自动恢复执行。这与模型 HTTP 请求可以进行的有限重试是不同的策略。

## 6. 有意不支持的范围

- 其他协议版本，包括不同代际的初始化和 HTTP 协议；也不支持旧的 `2024-11-05` HTTP+SSE transport。
- HTTP GET 后台事件订阅、`Last-Event-ID` 恢复、自动重新初始化和自动工具重放。只消费当前 POST 响应流中的通知；stdio 的通知在读取 RPC 时消费。
- OAuth discovery、浏览器授权、refresh token；仅接受宿主事先提供的明确 bearer credential。
- sampling、elicitation、roots、resource 自动获取、prompts、completions、tasks、多轮输入请求及 task-required tools。
- 任意 JSON Schema 扩展、网络 resolver、任意Unicode工具名、无界消息和并发 multiplexing。

这些缺口会拒绝或保持未协商状态，不会伪装已经支持。真实生产接入应选择符合这一明确子集的服务。

## 7. 验收方法

```bash
cargo test -p agent-mcp
```

测试创建真实 loopback HTTP/SSE 服务和真实 Python stdio 子进程，不请求模型 API 或外部 MCP 服务。stdio 测试要求 Linux 隔离后端实际成功，不把“探测到 unshare 命令”当成成功，也不跳过后偷偷走宿主执行。

覆盖初始化、分页、稳定命名、schema 预检、权限拒绝、精确批准、Registry 执行、Runtime 审批暂停/继续、结果返回模型、SSE UTF-8 分片、服务端 ping、元数据变化撤销、凭据与 redirect、协议版本和关联 ID、超时/断线/session 失效、外层 future 取消、stdio 断包与尺寸上限，以及 workspace/环境/网络隔离。
