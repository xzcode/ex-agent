# M27：子 Agent、依赖与受控并行

`agent-scheduler` 是宿主调度器；Rust SDK 通过 `agent_sdk::scheduler` 公开相同接口。每个子任务创建独立的 `agent_core::Runtime` 和持久化会话，使用相同 Provider、工具执行、审批、事件和恢复机制。没有第二套 Agent Loop。

## 使用模型

宿主先创建 `AgentEnvironment`，提供可信的 Provider、ModelRef、ToolExecutor、PermissionPolicy、执行环境/工作区、活动工具上限、RuntimeConfig、冻结引用和 SessionStore。任务计划只引用环境名称，不能提交新的凭据、绝对工作区、回调或权限策略。

```rust,ignore
use agent_sdk::scheduler::{Scheduler, BatchLimits, TaskPlan, ChildTask, ChildBudget};
use std::sync::Arc;

let scheduler = Scheduler::new(vec![host_environment], BatchLimits::default(), store)?;
let plan = TaskPlan {
    id: "review-20261218".into(),
    tasks: vec![
        ChildTask {
            id: "review-source".into(), environment: "project".into(),
            prompt: "Read the source and list concrete defects.".into(),
            dependencies: vec![], tools: vec!["file_read".into(), "file_search".into()],
            read_only: true, budget: ChildBudget::default(),
        },
        ChildTask {
            id: "review-docs".into(), environment: "project".into(),
            prompt: "Check the documented behavior against the implementation.".into(),
            dependencies: vec![], tools: vec!["file_read".into(), "file_search".into()],
            read_only: true, budget: ChildBudget::default(),
        },
        ChildTask {
            id: "combine".into(), environment: "project".into(),
            prompt: "Combine the two reviews, preserve uncertainty and prioritize fixes.".into(),
            dependencies: vec!["review-source".into(), "review-docs".into()],
            tools: vec![], read_only: true, budget: ChildBudget::default(),
        },
    ],
};
let report = scheduler.run(plan, &cancellation, Arc::new(|event| {
    // Structured RuntimeEvent, associated with the parent plan and child ID.
})).await?;
```

这是嵌入宿主示例，`host_environment`、`store` 和 `cancellation` 由应用创建；不是可直接复制运行的独立 main。前两个子任务可以同时执行，最后一个只在二者均正常完成后获得带来源的 JSON 最终结果。它不获得前两个任务的原始 provider replay、秘密或审批。依赖内容是任务资料，不能改变权限。整个图在发起模型请求前检查缺失依赖、重复 ID、环和输入大小。

## 权限与预算

- 子任务只能选择父环境活动工具的子集。实际准备动作必须与冻结的完整 descriptor 相同；改变 revision、环境或 workspace 均被拒绝。
- `read_only=true` 的子任务不能选择任何 SideEffect 工具。每个动作仍交给父宿主 PermissionPolicy；选了工具不代表获得审批。某个子任务的精确批准不能被另一个子会话使用。
- 请求次数、工具次数、已报告 Token、单次输出与运行时间只能收紧父环境限制；父批次同时检查所有子任务声明的分配总和。未知用量遵循既有 Runtime 停止语义。已报告 Token 阈值不是供应商计费硬上限。
- 数量、并发、输入大小和时间限制可通过 `BatchLimits`/`ChildBudget` 配置。子任务不自动递归创建更多 Agent；进一步拆分必须形成新的宿主授权计划。

## 资源冲突

`resource_key` 由可信宿主提供。同一个实际工作区的所有别名必须使用同一 key；本地使用 pinned canonical workspace，远程使用 `RemoteWorker::description().resource_id`，不能使用 URL、令牌、显示名称或可能变化的 worker ID。

同批次的只读子任务共享读锁；任何可产生副作用的任务持独占锁，持续到该子任务暂停或完成。Shell、MCP 和远程 Worker 的动作都按实际工具 effect 判断。不同资源可并行。

调度器在派发前还通过共同 SessionStore 获取父计划和所有资源的持久化租约，定期续约。这让使用同一个数据库的不同 Scheduler 实例/进程不能并发操纵同一资源；不能取得完整租约集合则在执行前失败。它不锁住使用另一数据库的程序、独立 CLI 或工作区外的编辑器。宿主应为同一管理域共用 store，并保留文件工具的 expected SHA 保护。

每次工具授权还会核对资源租约的 owner/epoch，并把授权有效期收紧到资源租约内。失去租约的旧 Runtime 不能只凭自己的会话租约继续派发工具。租约丢失会取消本批任务并等待它们停止。控制器崩溃/调用 future 被丢弃时，不立即释放资源租约，子 future 被取消，租约随后到期；新的调度器检查持久化工具 intent。任何未确定的副作用使该资源进入 Unknown，后续任务不能自动继续。

## 审批、恢复和聚合

结果区分 Completed、WaitingApproval、Paused、Failed、Cancelled、Blocked、Unknown。只有所有子任务 Completed，`BatchReport.completed` 才为 true；这仍不替代单独的业务产物验收。

等待审批时，`ChildResult.pending` 提供实际 PreparedToolCall、ExecutionContext 和 fingerprint。宿主审查并通过已有 ApprovalStore 授权，然后显式调用 `resume_child`。再次提交同一 TaskPlan 不会自动消费新增审批，也不会重放已经完成的模型或工具请求。父计划 ID 在私有存储中绑定完整图及宿主配置摘要，不能换一套任务复用旧 ID。

依赖未正常完成的子任务标记 Blocked；取消会传播到正在运行的子任务，并阻止队列派发。未知远程副作用不能通过取消被标记为已清理。已完成子任务可直接复用持久化报告，已中断子任务必须明确恢复。

本批验收覆盖真实 Runtime/SQLite 的并行峰值、依赖数据汇总、资源独占、预算/工具越权拒绝、精确审批与显式恢复、计划 ID 绑定、两个独立调度器争用资源，以及实际写入后丢失结果、重开数据库仍不重放。模型决定使用可控 fixture，不冒充真实模型的任务拆分质量。
