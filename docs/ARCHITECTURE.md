# EX Agent 通用执行引擎架构 v1

状态：M11–M30 工程实现已落地；真实模型和各平台构建证据单独记录。当前状态以 [M26–M30 验收](M26-M30-ACCEPTANCE.md) 与同提交 CI 为准，稳定发布仍受真实验收门禁约束。

当前落地二十个 crate：protocol/core、mock、tools、CLI、共享 HTTP/SSE、四个模型适配器、SQLite、policy、local executor、MCP、profiles，以及 Worker、Scheduler、共享 Host、SDK 和 Service。Core 只依赖端口；文件系统、子进程、网络、凭据、具体 Profile 和 UI 留在适配器。CLI、API、Coding、Office 与子 Agent 已复用同一 Runtime。使用见 [ENGINE_GUIDE.md](ENGINE_GUIDE.md)、[api.md](api.md)，当前边界见 [RELEASE.md](RELEASE.md)。

## 1. 产品定位

EX Agent 是 Rust 原生、独立可嵌入的通用 Agent Harness，而非某一模型的客户端或仅限代码的助手。CLI 提供独立交互入口，EX Pilot 通过结构化 API 接入管理端；Coding、Office、DevOps 等通过 Profile、工具、Skills 和权限组合实现，不各自复制 Runtime。EX Pilot 集成不能成为 EX Agent 独立运行的前提。

坚持自主 Agent Loop、原始模型 HTTP 和可解释实现。不依赖现成 Agent 框架。不训练模型。不将产品核心绑定在某一家厂商 API、MCP 或某个 UI 上。成熟的通用 Rust 库可以按需引入，避免重新发明通用基础设施。

## 2. M10 审查与迁移约束

- runtime.rs 已有有界循环、状态、重试、报告与反馈，保留行为；它直接持有 reqwest Client、API Key、OpenAI JSON 字段及 wire_tools，需要拆分。
- streaming.rs 将 provider 专属 SSE JSON 解释和 stdout 输出混在一起；拆为传输解码、provider 事件归一化和独立事件展示。sse.rs 的分块及 UTF-8 测试可复用。
- registry.rs 已有 Tool trait、内部 ToolDefinition、注册表与输入检查；openai_definition 应迁到 adapter。现阶段仅支持平面 object、integer/string，且同步执行，不能作为产品级 Schema 或权限机制。
- history 是原始 Value 数组且存 RAM；保留完整 replay 数据，但增加类型化记录与持久化。回滚模型上下文不能撤销已发生的工具副作用。
- retry.rs 有保守错误分类、退避及限次；提取 provider 错误到统一分类，明确 unknown usage、超时、取消和副作用状态。
- 目前每响应一个工具、没有真实 API 独立验证、没有权限沙箱、没有持久化，不能当作生产环境工具执行器。
- 不改动 lessons/m01 至 lessons/m10 的课程源码、独立 Cargo 项目与各课 CI。新工程在根目录独立 Cargo workspace 开发。

## 3. 逻辑架构与依赖

```mermaid
flowchart TD
    CLI["CLI / SDK / API"] --> Host["共享 Host / 调度"]
    Host --> Core["Agent Core"]
    Core --> Models["ModelProvider 端口"]
    Core --> Tools["ToolExecutor 端口"]
    Core --> Store["SessionStore 端口"]
    Models --> Providers["四种 HTTP 适配器与 Mock"]
    Tools --> Registry["Registry 与活动工具快照"]
    Registry --> Policy["动作授权与执行检查"]
    Policy --> Pure["可信纯工具"]
    Policy --> Restricted["本地隔离 / MCP / Worker"]
    Store --> SQLite["SQLite / 租约 / CAS"]
```

架构依赖规则：protocol 为共享数据模型；core 依赖 protocol，定义 ModelProvider、ToolExecutor、SessionStore、EventSink 等端口（ports）；具体 adapter/工具/存储实现依赖 core 端口，CLI 负责装配，不反向依赖 CLI。Core 不 import reqwest、不构造 OpenAI/Claude wire JSON、不读取 stdin、不直接输出 stdout、不访问 API Key。连接、认证、SSE/HTTP 细节在 provider 内，运行权限在 executor/policy 层。禁止模块依赖环。

M11 最小 Cargo workspace（实际按需要增加）：

```text
Cargo.toml
crates/
  agent-protocol/        # 共享 ID、请求、结果、事件、错误与用量
  agent-core/            # Loop、Runtime、接口、控制策略
  agent-provider-mock/   # 确定性离线 ModelProvider
  agent-tools/           # 注册中心、教学计算工具
  agent-cli/             # 应用入口与依赖装配
lessons/                 # M01–M10 原样保留
docs/                    # 架构、决策、验收与使用文档
```

M12 起按阶段增加 agent-provider-openai、agent-provider-anthropic、兼容 API/Gemini 等；session、sandbox、MCP、worker、server 先以适当模块实现，确有独立依赖/复用边界再拆 crate。不一次创建大量空模块。提交根 Cargo.lock；workspace 显式 members，不纳入旧 lessons。

## 4. 统一模型协议（语义层，不是 wire 格式）

概念类型，M11/M12 实现时细化，非已经存在的接口：

```rust
struct ModelRequest {
    model: ModelRef,
    instructions: Vec<Instruction>,
    history: Vec<ConversationItem>,
    tools: Vec<ToolDefinition>,
    options: GenerationOptions,
    replay: ProviderReplay,
}

enum ModelEvent {
    Started,
    TextDelta { item: ItemId, part: PartId, text: String },
    ReasoningSummaryDelta { item: ItemId, text: String },
    ToolCallStarted { id: CallId, name: String },
    ToolArgumentsDelta { id: CallId, chunk: String },
    ToolCallReady { call: ToolCall },
    UsageUpdated(Usage),
    Finished { reason: StopReason },
    Failed(ModelError),
}

enum StopReason {
    FinalAnswer, ToolCalls, OutputLimit, Refused,
    Incomplete, Cancelled, ProviderOther,
}
```

ModelProvider::generate(request, cancellation, event_sink) -> async Result<ModelTurn, ModelError>；ModelTurn 含完整输出项、已完成调用列表、stop_reason、usage、provider replay。这里的接口是设计示意，实际采用可对象安全的 boxed future 或同等实现；需要异步、可取消、可注入 mock、明确 Send/Sync 约束。

- ModelRef 包含 provider、model、connection 标识。认证信息只存在连接配置或安全凭据接口，不进入模型上下文、普通事件及日志。
- ProviderCapabilities 声明 streaming、tools、parallel calls、结构化输出、附件模态、上下文/输出限制等；不支持的能力必须显式拒绝或经过明确的兼容策略，不能悄悄改变语义。
- 规范化的 Text/Tool/Usage 等事件给 core 与 UI 使用；完整原始 replay 数据按 provider/connection/session/协议版本隔离、保序保存，尤其是 OpenAI reasoning/phase、Claude thinking/signature 等不应被无损假设删除或改写。仅保留 API 实际返回并允许重放的数据，不尝试解密。
- 不能把一家厂商的原始 output 数组直接发送给另一家。切换厂商必须在明确的安全边界（没有未完成工具调用）构造兼容的新上下文，必要时摘要或要求确认；不承诺无损迁移推理状态。
- SSE 是传输格式，模型事件不是统一行业协议；解析器保留 data/event/id 等，支持任意分块、UTF-8、事件大小限制；adapter 决定业务字段、结束条件、Usage 增量或累计规则。
- 仅在收到可信的完整、成功且允许执行的模型响应后，执行完成的调用；不根据 delta 或局部 done 提前触发有副作用操作。
- Usage 包含可选的输入、输出、缓存、推理等字段和来源，区分未知、实际报告、估算，不能将缓存/推理子项重复计入总量；累计事件不能重复相加。

## 5. Runtime 与会话

Run 是应用层的工作任务（可跨多个 Turn）；Session 保存会话；Turn 表示一次用户交互；Step 表示一次模型推理逻辑步骤；Attempt 表示含重试的实际请求；一个 Step 可产生多个 ToolCall。ID 独立且可追踪。Core 使用结构化接口，而非厂商原始字段判断下一步。

模型无更多工具调用只是结束本轮的信号，不等于业务验收成功。拒绝、输出上限、断流、用户取消、权限拒绝、预算停止与正常文本回答应分别报告；任务是否通过验收使用独立结果字段或明确验证器。

Runtime 负责状态机、调用循环、请求次数/时间/Token 预算、取消、错误分类及重试。按 provider capability 下发输出上限；已报告 Token 阈值和费用估算均不是绝对计费上限，未知用量按策略停止或继续并明确标记。不得设置不可修改的低轮数/时间/文件数量限制；提供可配置策略及明确停止原因，避免无限循环。

事件采用 session/run/turn/step/attempt/call 标识及单调 sequence，区分模型流与 Runtime 生命周期。上层可订阅、取消、查询报告；CLI、SDK、日志呈现独立。需要处理慢消费者与背压、脱敏和事件版本演进。默认不记录凭据、完整敏感输入或原始 opaque payload 到普通日志。

## 6. 工具系统

ToolRegistry 保存全部工具；ActiveToolSet 是本次模型请求暴露的工具定义快照。ToolDefinition 使用内部 name/description/input_schema，附可选来源、能力、风险、权限、并行性和输出说明。Provider 负责 wire 转换。ToolCall 保留稳定调用 ID、名称、结构化/文本参数及来源。ToolResult 支持成功、失败、拒绝、取消、未知执行状态与文本/JSON/受控附件引用。

ToolExecutor 流程：解析 → 验证（Schema + 语义约束）→ 检查本轮 active set → 权限决策 → 选择执行环境 → 执行并记录 → 反馈。Schema 不受支持时拒绝或明示兼容，禁止仅凭模型遵循提示词授权。注册工具时支持命名冲突处理、插件生命周期、信任来源。

先实现本地 native 工具，再引入 MCP client；同一 Registry 管理 native/MCP/HTTP 等能力。工具发现作为独立模块，可由本地任务相关性选择或提供 search_tools 工具：发现结果不自动授权执行；后续请求必须携带正式工具定义，且在 active set 内。稳定核心工具前缀与按需工具集合可优化上下文/缓存，但不得牺牲权限。

## 7. 安全与恢复

执行工具前强制授权和 workspace 边界检查，默认最小权限；批准范围应关联具体参数、路径、目的地、执行环境及有效期。系统提示词不能代替权限。文件写入、Shell、网络、MCP 与远程 Worker 在对应的隔离/权限验收通过后再开放；默认不提供任意主机管理或静默提权。网络访问、秘密注入、外部副作用单独控制。外部内容视为数据而非高权限指令。

SessionStore 持久化消息、原始 replay、任务状态、执行记录、事件和用量（默认 SQLite，设计后续迁移与敏感数据保护）。先持久化调用 intent 和授权，执行后持久化结果，再把结果反馈模型。进程中断后若工具结果未知，不盲目重跑；按工具幂等能力、幂等键或人工确认恢复。禁止宣称任意外部操作 exactly-once。重试模型请求不能重跑工具；回滚对话不能删除执行审计或费用统计。

ExecutionEnvironment 抽象文件、进程、网络、产物访问；Local/Remote Worker 提供认证、任务授权、结果查询与产物传输，不把远程执行细节写进 core。并行调用检查资源冲突、权限和依赖；同一 Runtime 的工具执行保持串行，独立子 Runtime 由 Scheduler 协调。

## 8. Profile、Skills 与应用

AgentProfile = 指令模板 + 模型/预算选择 + 工具集合 + Skills + 权限/执行策略 + 可选验收规则。Coding 以代码搜索、patch、测试为中心；Office 以文档、表格、报告等产物为中心；DevOps 使用受限运维工具。Skill 是专业知识、步骤和资源，不是权限授权，也不替代 ToolExecutor；加载不可信资源需保持信任边界。

M25 用至少两种 Profile 验证同一个 Core，不复制 Loop。SDK/API 和 EX Pilot 通过 run/session/events/cancel 等稳定接口集成，CLI 保持独立可用。

## 9. 工程质量与验收

- M11 优先建立最小可运行工作区与 mock 回归，不一次性搬完或重写十课；原课程作为可执行参考。
- 每个 adapter 必须有真实形态脱敏 fixture、分块 SSE、错误、工具调用、usage 和 replay 契约测试；只有经过真实 API 的 smoke test 才标记 live 已验证。测试不得要求将密钥提交仓库。
- 默认无网络模型调用的确定性 CI；真实 API smoke 为单独显式操作。验证关键风险与实际可运行链路，不重复无价值测试。
- 工具副作用之前先验证授权、持久化意图与隔离；异常路径测试优先。
- 文档标明设计/实现/离线通过/live 通过的区别；不把 mock 演示当成实际智能表现。
- 每个里程碑小步提交；重大协议、依赖、安全和兼容决策写明理由。第一阶段仍保留学习价值，第二阶段以工程质量和验收为主。

详细实施路线见 [ENGINE_ROADMAP.md](ENGINE_ROADMAP.md)。


## 10. M16–M20 已落实的架构决定

1. **持久化状态先于可见事件。** 用户输入、完整模型响应、工具结果、状态转换及最终报告有明确的原子提交边界。SQLite 的 revision CAS 与租约 epoch 防止旧 Runtime 覆盖新状态。存储失败使当前实例停止执行，必须重新打开权威 checkpoint。
2. **区分已返回响应、已执行工具和未知结果。** `ModelReturned` 保存完整 `ModelTurn`，`ModelFailed` 保存完整错误；重启后直接消费响应或错误决定，不把失败当作新步骤。退避截止也持久化。工具 intent 与 outcome 分两阶段保存；只有已知结果能够回放给模型。Intent/Unknown 不因预算耗尽被清除，也不自动重新执行。
3. **区分模型上下文和不可变归档。** 失败任务按既有语义回滚 model-visible history，`UserMessage`、`ModelTurnReceived` 与 `ToolFinished` 事件及工具 journal 保留原始材料。`/reset` 不删除审计。M17 压缩只作用于单次请求副本，原始 replay 与历史不改写。
4. **取消是一种可恢复暂停。** `RunPaused` 保留当前 checkpoint；`RunFinished` 必须与报告、终态和 checkpoint 清除在同一事务。显式 abandon 产生终止事件；未知受限副作用不能由此跳过。单会话由 Rust 独占借用及数据库租约控制，共享 `RunLimiter` 限制多会话同时运行；同一模型响应中的工具本阶段依次执行。
5. **描述、活动范围与权限分开。** 发现工具只提供候选；活动快照只决定模型可请求哪些工具；policy 对参数、工具版本、执行身份、环境和能力需求作精确授权。Native Rust 扩展仍属于可信宿主，尚无用于不可信代码或实际副作用的隔离执行器。
6. **上下文估算不冒充账单。** 基于 UTF-8 序列化字节的保守估算包含 replay 与工具定义；窗口不足时按完整用户回合做带来源的确定性摘录。无法保留用户原文和错误反馈则停止。provider 报告用量、部分已报告用量与未知请求分开统计。

存储 schema 当前为 v1；Runtime event 为 v2，包含 Session/Run/Turn/Step/Attempt 和会话内单调 sequence。API 尚处于 0.x 演进期，异步工具端口和显式返回 Result 的 reset 属于本批接口调整。历史教学代码保持独立。


## 11. M21–M25 已落实的架构决定

1. **权限与执行能力同时成立。** `ExecutionBoundary` 由可信宿主安装，绑定完整注册 descriptor、workspace 和确切能力要求。路径预检、工具声明或旧 namespace 探测都不能代替实际执行后端。所有写入、进程和 MCP 调用另需 exact action 审批。
2. **真实执行分两类后端。** 文件采用 pinned dirfd + Linux openat2 解析、原子替换和 expected SHA-256；进程采用私有 user/mount/network/IPC/PID namespaces、chroot、readonly runtime、能力移除和 seccomp。外层 future Drop、取消与宿主退出均需终止实际进程树。没有无隔离 fallback。
3. **MCP 仅适配工具协议。** stdio 服务在同一本地沙箱内运行；HTTP 只连接宿主明确配置的 endpoint。服务端 metadata、schema、annotations 和结果都是不可信数据。导入目录不自动激活；凭据及 metadata 变化会使原快照失效。MCP 2025-11-25 子集和缺口明确列出。
4. **Profile 不复制执行循环。** Coding、Office 配置宿主角色说明、活动工具和引用数据。AGENTS/Skill 原文只进入引用上下文。会话在私有 SQLite 中冻结 ProfilePlan，重启不重新加载被模型修改的参考内容。Core 对 `host_data` 只做存储，不理解角色或技能语义。
5. **验收独立于最终回答。** 宿主 TaskContract 在运行前加载；验收器重新读取产物并核对当前 run 已授权执行 journal。CLI 配置、数据库和合同在 workspace 外，防止模型通过改动自身审批或验收依据取得“成功”。
6. **保留恢复限制。** 已完成工具结果可回放，未知副作用不自动重跑。真实副作用后端没有改变 M16 的 unknown 规则；通用外部 reconciliation、远程 worker 和调度仍需后续里程碑。

存储 schema 保持 v1，新增带默认空值的不可变 `host_data` 字段；旧 v1 会话能读取。Runtime event 仍为 v2。支持平台是当前 Linux 后端，跨平台实现及正式分发留待 M30。

## 12. M26–M30 已落实的架构决定

1. **宿主组装共享，核心保持独立。** `agent-host` 从 CLI 提取配置、Provider/Profile/Worker 组装；CLI 与 SDK 调用相同宿主接口，Core 仍只依赖内部协议和端口。SDK 与 HTTP service 不复制 Loop。
2. **Worker 是受限执行边界。** Worker 固定工具、workspace 和认证范围，先持久化 intent 再派发；断连后通过 fingerprint 查询已有记录，Unknown 不自动再次执行。远程 endpoint、认证和目录变化会使旧配置失效。产物以实际字节和 SHA-256 校验。
3. **会话身份与资源身份分开。** 远程会话绑定具体环境配置；共享物理工作区的 `resource_id` 由机器、canonical 路径和文件系统身份产生，不受 worker 名称、token、域名或转发端口影响。API 的持久化资源占用覆盖运行、待审批和 Unknown，避免换连接绕过互斥。
4. **子 Agent 只能收紧父级能力。** Scheduler 在模型请求前校验 DAG、工具子集和预算；每个子任务有独立 Runtime、会话与事件。跨实例通过 SQLite 资源租约协调，并在每次动作授权时检查 owner/epoch、续租及限制授权有效期。依赖结果按不可信数据引用，不传递审批。
5. **协议版本分别固定。** 外部 HTTP API 为 v1，内层 RuntimeEvent 为 v2，Worker 协议为 `ex-agent-worker/v1`。EX Pilot 使用结构化接口，不解析 CLI 输出。客户端游标可以重连；request_id 的幂等绑定不能改变已接受的 prompt 或任务范围。
6. **停止成功必须有执行证据。** 取消请求不等于底层进程已停止；`cleanup_confirmed` 独立传递。SDK shutdown 检查所有未决副作用，Unknown 返回未确认并保留资源占用，应用不能因此解除恢复保护。
7. **平台能力写入产物。** 五个平台原生构建控制端；实际文件与进程隔离仍只在满足要求的 Linux Worker 上启用。发布包 manifest 记录 commit、目标、协议、能力范围与 SHA-256。稳定发布另需真实模型验收记录；离线测试与真实 API 证据分别保留。
