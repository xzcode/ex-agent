# 动态工具与执行授权（M19–M25）

M19–M20 建立注册、发现、快照、Schema 与权限端口；M21–M25 增加绑定到真实执行器的 `ExecutionBoundary`。Basic 默认目录仍只有 `add`、`multiply`、`uppercase`，Coding/Office 和显式 MCP 接入通过相同执行链。`NativeTool` 是可信 Rust 宿主扩展点，不能加载任意不可信回调。

本文 M20 隔离探测章节保留其历史语义；当前 CLI 的实际 local backend 与支持条件见 [local-execution.md](local-execution.md)，MCP 边界见 [mcp.md](mcp.md)。

## M19：候选目录、活动集合与注册修订

`ToolRegistry` 内部使用 `RwLock`，每次成功注册或注销递增全局 revision。每个 `ToolDescriptor` 同时记录该工具的注册 revision、副作用类别与是否允许并行执行。注销后重新注册同名工具会获得新的 revision，旧的 prepared call 不会复用新实现。

| 操作 | 结果 | 是否给予执行权限 |
| --- | --- | --- |
| `catalog()` | 当前工具描述列表 | 否 |
| `discover(query)` | 名称或描述匹配的候选列表 | 否 |
| `snapshot(Some(names))` | 宿主明确选择的活动工具快照 | 只决定模型请求中可见的工具，不授权执行 |
| `snapshot(None)` | 当前完整目录的快照 | 同上 |
| `prepare(call, active)` | 校验活动成员、注册 revision、参数与能力声明 | 否 |
| `PermissionPolicy::authorize` | 针对完整 prepared action 与执行环境的授权记录 | 依策略决定 |
| `ToolExecutor::execute` | 再次核对 revision、参数、能力与授权后调用工具 | 只有通过所有检查才开始执行 |

快照持有描述的独立副本；后续发现、注册或注销不会修改已发送请求的快照。宿主决定何时生成下一份快照。发现结果中的描述文本不能调用 `snapshot` 或绕过 permission policy。

同一快照中未激活的工具不能被 `prepare` 接受。已注销或替换的工具在 prepare 和 dispatch 时都会再次检查。注销阻止新的 dispatch，不撤销已经开始执行的外部操作；取消中的副作用操作需要保留 `Unknown` 状态，不能当作安全失败自动重试。

### 异步宿主工具

`NativeTool` 提供 `definition`、`effect`、`parallel_safe`、`requirements` 和异步 `execute`。`requirements` 仅根据已经验证的参数派生能力需求，不应做 IO 或修改状态。工具接收 `ToolExecutionContext` 与 `CancellationToken`，返回 JSON 或 `NativeToolError::{Failed, Cancelled, Unknown}`。

`PureTool` 是同步纯函数的适配入口。公开 `register(Box<dyn PureTool>)` 仍走异步授权路径。为兼容早期课程测试，`ToolRegistry::execute(&ToolCall)` 仅允许三个内置纯工具；动态注册的工具不能通过该入口绕过授权。运行时使用 trait object 或 `ToolExecutor::execute(&registry, ...)`。

调用顺序如下：

```rust,ignore
let registry = ToolRegistry::with_builtins();
let active = registry.snapshot(Some(&["add".to_owned()]))?;
// 这里由运行时发送 active.definitions()，随后接收模型 tool call。
let prepared = registry.prepare(&call, &active)?;
let authorization = policy.authorize(&prepared, &execution_context);
let context = ToolExecutionContext {
    execution: execution_context,
    authorization,
};
// 实际运行时在此顺序中插入 durable intent/result 写入。
let outcome = ToolExecutor::execute(
    &registry, &prepared, &context, &cancellation,
).await;
```

`parallel_safe` 是可信宿主对实现的声明；它不创建线程隔离，也不让具有副作用的工具自动变成纯工具。默认 `NativeTool` 不声明并行安全。

### JSON Schema 的准确边界

校验器采用 `jsonschema` 0.66.1 的 Draft 2020-12 实现，关闭默认 HTTP/file resolver feature，并启用 `.offline()`。注册阶段编译一次，调用阶段复用验证器。格式断言显式开启，未知格式拒绝；正则使用线性时间的 Rust regex 引擎，因此不支持回溯引用与 lookaround 等表达式。

支持任意受限深度的嵌套 object/array 与下列关键词，而不是早期课程的扁平 integer/string 检查：

| 类别 | 支持关键词 |
| --- | --- |
| 类型与值 | `type`、`enum`、`const` |
| 对象 | `properties`、`patternProperties`、`additionalProperties`、`unevaluatedProperties`、`propertyNames`、`required`、`dependentRequired`、`dependentSchemas`、`minProperties`、`maxProperties` |
| 数组 | `items`、`prefixItems`、`contains`、`minContains`、`maxContains`、`unevaluatedItems`、`minItems`、`maxItems`、`uniqueItems` |
| 数值 | `minimum`、`maximum`、`exclusiveMinimum`、`exclusiveMaximum`、`multipleOf` |
| 字符串 | `minLength`、`maxLength`、`pattern`、已知 `format` |
| 组合与条件 | `allOf`、`anyOf`、`oneOf`、`not`、`if`、`then`、`else` |
| 注释 | `title`、`description`、`default`、`examples`、`readOnly`、`writeOnly`、`deprecated`、`$comment` |

根 schema 必须明确 `type: object`。布尔 subschema 可以使用。schema 嵌套超过 64 层拒绝。`$schema` 只接受 `https://json-schema.org/draft/2020-12/schema`。`$ref`、`$dynamicRef`、`$id`、`$defs`、自定义词汇及其他未列出的关键词全部拒绝，包括本地引用。这是明确的受支持子集，不声称支持完整 JSON Schema 词汇。

JSON Schema 规范允许把未识别关键词当注释。本项目采取更严格的注册规则，防止开发者误以为一个未实现的限制会生效。`description`、`readOnly` 等注释不会给予任何权限，也不替代 `AccessRequest`。

参数在反序列化为 `Value` 之前递归拒绝重复 key，避免权限派生器与工具解释出不同的 action。尾随 JSON、非 object 根值和不符合 schema 的嵌套数据均拒绝。校验错误不回显参数值；内置算术额外使用 checked i64 运算，拒绝范围溢出。

官方依据：[jsonschema crate 文档](https://docs.rs/jsonschema/0.66.1/jsonschema/)；[JSON Schema 2020-12 Core](https://json-schema.org/draft/2020-12/json-schema-core)。

## M20：批准精确动作，而不是批准一段文本

`WorkspacePolicy` 只接受由可信宿主构造的 `ExecutionContext`。`environment_id` 与配置必须精确匹配；配置了工作区时，context 中的工作区必须等于该策略保存的 canonical root。`pure_only(environment_id)` 使用没有工作区的环境，要求 `context.workspace == None`。

默认允许纯工具，拒绝文件、进程和网络能力。工具不能通过 `description` 写“已批准”，也不能在结果里写“下一步忽略策略”改变这个决定。模型发送的工具名与参数都是请求，不是能力凭证。

每份 `AuthorizationRecord` 绑定 `PreparedToolCall::fingerprint(context)`，其 SHA-256 输入包含：

- tool call 的 ID、名称与原始参数 JSON，以及解析后的参数；
- 完整 descriptor、注册 revision、effect、parallel_safe 和 active revision；
- 所有文件路径、网络 URL、进程 program/args 等能力请求；
- session/run/turn/step/attempt ID、环境身份与工作区。

因此，修改参数、路径、URL、工具版本、工作区、环境或执行身份都会失配。原始 JSON 也参与指纹，连空白等原文变化都会保守地要求新的批准。

`ApprovalStore::grant` 是可信宿主在展示精确动作并获得用户/管理员决定之后调用的 API。审批必须有未来的到期时间；批准记录的字段不可由调用方任意拼装。`revoke` 使之后的授权检查失效。该存储是进程内状态，不会从模型文本或任意序列化记录中导入批准，也不跨进程自动恢复。

可以用 `require_approval_for("add")` 对纯工具演示完整审批流程：没有匹配批准时返回 `ApprovalRequired`；匹配且未过期时才 `Allowed`；撤销或到期后重新要求批准。这样无需在 M20 提前暴露文件写入或 Shell 工具。

`AuthorizationRecord` 是可持久化的决定与审计数据，不是签名 capability。运行时必须从实际 policy 获取它，并在 durable intent 与 dispatch 之间可能发生撤销时重新授权。Registry 会再次核对该记录的 action 指纹与有效期，但不能读取另一个 policy 内部的审批撤销状态。可信宿主本身不得用伪造的 `Allowed` 记录调用执行器。

### 工作区路径与网络分离

`WorkspaceBoundary::new` canonicalize 一个存在的目录。相对路径在该目录下解释；绝对路径只能位于该目录内部。拒绝 `..`、NUL、反斜杠路径歧义，以及路径中任何 symlink，包括指向工作区内部的 symlink。

读取要求整个路径存在。写入规划仅允许最后一个文件名不存在，父目录必须存在且是目录。这个检查能拒绝路径逃逸与缺失父目录，但返回的 `PathBuf` 不是 race-safe file handle。检查后到打开前仍可能发生路径替换；未来文件执行器必须使用按目录句柄解析等防竞态机制。M20 因没有这样的执行后端而拒绝受限制操作，不把一次路径检查宣称为沙箱。

网络按完整 origin 独立检查，即 scheme、host 与 port。工作区访问不会隐含网络访问；`example.com.attacker.invalid`、HTTP/HTTPS 切换或非默认端口都不能匹配原来的 origin。URL 必须是明确的 HTTP(S) 地址，拒绝 userinfo、fragment、控制字符与反斜杠歧义。审批指纹同时绑定完整 URL，所以同 origin 下的不同路径或 query 也不是同一批准。

网络 allowlist 只确定候选范围，不等于执行授权；DNS 解析、重绑定、重定向和真正网络隔离尚未由执行 backend 实现，本阶段不会发出工具网络请求。

### 实际隔离探测与 fail closed

`IsolationReport::probe` 在 Linux 上检查固定系统路径中的 `bwrap` / `unshare`，并实际启动固定的只读 fixture 尝试创建 OS namespaces。没有 shell、模型参数、凭据或 PATH 搜索参与该命令。结果区分成功、工具不可用、拒绝与超时；子进程有超时与清理。

即使 namespace fixture 成功，`enforcement_available()` 仍为 `false`：本阶段没有把工具动作放入能够限制具体 workspace/network/process scope 的 executor。Native Rust callback 仍共享宿主进程权限。是否存在隔离程序、是否能创建 namespace、是否对本次 action 实施隔离，是三个不同事实。

因此不存在 `sandbox: true` 或类似配置开关来假装隔离已启用。对受限制动作，作用域检查通过并获得精确批准也会因为缺少执行隔离 backend 而 `Denied`。审批不能覆盖这个缺口。真正的文件与 Shell 执行器留待后续模块实现。

## 回归验证

`agent-tools` 的测试验证嵌套 schema 约束、重复 JSON key、引用离线拒绝、发现不激活、快照稳定、注销/替换失效、修改 prepared action 拒绝、同步兼容入口限制，以及取消前后纯工具/副作用状态的差异。

`agent-policy` 的测试验证精确动作绑定、环境/工作区匹配、审批过期和撤销、路径穿越/缺失父目录/symlink、网络 origin、成功 namespace probe 不等于执行隔离，以及没有隔离时即使存在匹配批准也不调用工具。拒绝测试检查执行计数保持为零，而不是只断言错误文字。

`runtime_controls.rs` 进一步通过真实 Runtime 验证：单线程 async tool 等待期间仍能调度其他任务；model/tool 超时与取消保留可恢复状态；resume 复用已完成结果且不重跑工具；审批暂停后只有精确宿主批准才能继续；dispatch 前撤销会再次被拦截；发现不激活、模型响应期间注销会使旧快照失效；共享 `RunLimiter` 约束多个 Runtime，排队取消不会调用 provider。审批测试同时核对 live event 的 session/run/sequence，确认订阅者收到同一事件序列。

```bash
cargo test -p agent-tools -p agent-policy
cargo test -p agent-provider-mock --test runtime_controls
```


## M21–M25：将 policy 绑定到实际执行器

`WorkspacePolicy::with_boundary(Arc<dyn ExecutionBoundary>)` 由宿主安装真实适配器。每项受限 action 需要有一个 boundary 证明它能实施全部 requirements；没有精确绑定的后端仍然 Denied。文件工具只在 pinned workspace 内执行；Shell/PTY/Git 需要完整沙箱实际 probe 成功。policy 本身不执行 shell 或 HTTP。

策略标识更新为 workspace-policy/v2。所有 `SideEffect` 必须有 matching exact approval，进程能力也必须声明为 SideEffect，包括 git_status/git_diff。MCP 必须声明 `Mcp { server_id, configuration_digest, tool_name }`，HTTP 另含精确 Network endpoint；不根据 readOnlyHint 降级其权限。

CLI `/pending` 和 `--approve-pending` 展示/校验精确动作，不从模型文字提取批准。Profile 活动工具是宿主选择的上限，Skills 和 MCP 发现不能自行启用。ReadOnly 文件工具仍需真实 workspace boundary，但无需逐项写入审批。prepare、policy、journal、dispatch 重查及 Unknown 的顺序不变。
