use agent_core::{
    CancellationToken, ModelEventSink, ModelFuture, ModelProvider, PermissionPolicy, RuntimeConfig,
};
use agent_policy::{ApprovalStore, WorkspacePolicy};
use agent_protocol::*;
use agent_scheduler::*;
use agent_store_sqlite::SqliteStore;
use agent_tools::{NativeTool, NativeToolError, NativeToolFuture, ToolRegistry};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
struct CounterProvider {
    calls: AtomicUsize,
    active: AtomicUsize,
    maximum: AtomicUsize,
}
impl ModelProvider for CounterProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    fn generate<'a>(
        &'a self,
        request: &'a ModelRequest,
        cancellation: &'a CancellationToken,
        _events: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.maximum.fetch_max(active, Ordering::SeqCst);
            let cancelled = tokio::select! { _=cancellation.cancelled()=>true, _=tokio::time::sleep(Duration::from_millis(45))=>false };
            self.active.fetch_sub(1, Ordering::SeqCst);
            if cancelled {
                return Err(ModelError::cancelled());
            }
            let text = request
                .history
                .iter()
                .find_map(|i| {
                    if let ConversationItem::User { text } = i {
                        Some(text.clone())
                    } else {
                        None
                    }
                })
                .unwrap();
            Ok(ModelTurn {
                text,
                calls: vec![],
                stop_reason: StopReason::FinalAnswer,
                usage: Usage {
                    source: UsageSource::Reported,
                    total_tokens: Some(2),
                    ..Default::default()
                },
                replay: None,
            })
        })
    }
}
fn env(provider: Arc<dyn ModelProvider>) -> AgentEnvironment {
    AgentEnvironment {
        name: "host".into(),
        environment_id: "local-pure".into(),
        workspace: None,
        resource_key: "shared-resource".into(),
        model: ModelRef {
            provider: ProviderKind::Mock,
            connection: "fixture".into(),
            model: "fixture".into(),
        },
        instructions: Some("Host instructions are inherited.".into()),
        provider,
        executor: Arc::new(ToolRegistry::with_builtins()),
        policy: Arc::new(WorkspacePolicy::pure_only("local-pure")),
        allowed_tools: vec!["add".into(), "multiply".into()],
        config: RuntimeConfig::default(),
        host_data: BTreeMap::new(),
    }
}
fn task(id: &str) -> ChildTask {
    ChildTask {
        id: id.into(),
        environment: "host".into(),
        prompt: format!("result-{id}"),
        dependencies: vec![],
        tools: vec!["add".into(), "multiply".into()],
        read_only: true,
        budget: ChildBudget::default(),
    }
}
fn sink() -> ChildEventSink {
    Arc::new(|_| {})
}
fn scheduler(provider: Arc<dyn ModelProvider>, limits: BatchLimits) -> Scheduler {
    Scheduler::new(
        vec![env(provider)],
        limits,
        Arc::new(SqliteStore::open_in_memory().unwrap()),
    )
    .unwrap()
}

#[tokio::test]
async fn independent_children_overlap_but_dependency_receives_only_completed_data() {
    let provider = Arc::new(CounterProvider::default());
    let scheduler = scheduler(
        provider.clone(),
        BatchLimits {
            max_concurrency: 2,
            ..Default::default()
        },
    );
    let mut third = task("c");
    third.dependencies = vec!["a".into(), "b".into()];
    let plan = TaskPlan {
        id: "parallel".into(),
        tasks: vec![task("a"), task("b"), third],
    };
    let report = scheduler
        .run(plan, &CancellationToken::new(), sink())
        .await
        .unwrap();
    assert!(report.completed);
    assert_eq!(provider.maximum.load(Ordering::SeqCst), 2);
    let result = report.tasks[2]
        .report
        .as_ref()
        .unwrap()
        .final_answer
        .as_ref()
        .unwrap();
    assert!(result.contains("result-a") && result.contains("result-b"));
    assert_ne!(report.tasks[0].session_id, report.tasks[1].session_id);
}

#[tokio::test]
async fn exclusive_resource_tasks_never_overlap_even_with_spare_slots() {
    let provider = Arc::new(CounterProvider::default());
    let scheduler = scheduler(provider.clone(), BatchLimits::default());
    let mut a = task("a");
    a.read_only = false;
    let mut b = task("b");
    b.read_only = false;
    let report = scheduler
        .run(
            TaskPlan {
                id: "exclusive".into(),
                tasks: vec![a, b],
            },
            &CancellationToken::new(),
            sink(),
        )
        .await
        .unwrap();
    assert!(report.completed);
    assert_eq!(provider.maximum.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn rejects_escalation_graph_errors_and_aggregate_budget_before_requests() {
    let provider = Arc::new(CounterProvider::default());
    let scheduler = scheduler(
        provider.clone(),
        BatchLimits {
            max_total_attempts: 10,
            ..Default::default()
        },
    );
    let mut plan = TaskPlan {
        id: "budget".into(),
        tasks: vec![task("a"), task("b")],
    };
    assert!(scheduler
        .run(plan.clone(), &CancellationToken::new(), sink())
        .await
        .is_err());
    plan.tasks.pop();
    plan.tasks[0].tools.push("uppercase".into());
    assert!(scheduler.validate(&plan).is_err());
    plan.tasks[0] = task("a");
    plan.tasks[0].dependencies = vec!["missing".into()];
    assert!(scheduler.validate(&plan).is_err());
    plan.tasks[0] = task("a");
    plan.tasks[0].budget.max_attempts = 13;
    assert!(scheduler.validate(&plan).is_err());
    plan.tasks[0] = task("a");
    plan.tasks[0].budget.timeout_ms = None;
    assert!(scheduler.validate(&plan).is_err());
    assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn completed_plan_is_reused_and_id_cannot_be_rebound_to_another_graph() {
    let provider = Arc::new(CounterProvider::default());
    let scheduler = scheduler(provider.clone(), BatchLimits::default());
    let mut plan = TaskPlan {
        id: "once".into(),
        tasks: vec![task("a")],
    };
    assert!(
        scheduler
            .run(plan.clone(), &CancellationToken::new(), sink())
            .await
            .unwrap()
            .completed
    );
    let again = scheduler
        .run(plan.clone(), &CancellationToken::new(), sink())
        .await
        .unwrap();
    assert!(again.completed && again.tasks[0].reused);
    plan.tasks = vec![task("totally-new")];
    assert!(scheduler
        .run(plan, &CancellationToken::new(), sink())
        .await
        .is_err());
    assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn cancellation_drains_running_children_and_does_not_dispatch_queue() {
    let provider = Arc::new(CounterProvider::default());
    let scheduler = scheduler(
        provider.clone(),
        BatchLimits {
            max_concurrency: 1,
            ..Default::default()
        },
    );
    let token = CancellationToken::new();
    let signal = token.clone();
    let events: ChildEventSink = Arc::new(move |event| {
        if matches!(
            event.event.event,
            agent_core::RuntimeEventKind::ModelRequested
        ) {
            signal.cancel();
        }
    });
    let report = scheduler
        .run(
            TaskPlan {
                id: "cancel".into(),
                tasks: vec![task("a"), task("b"), task("c")],
            },
            &token,
            events,
        )
        .await
        .unwrap();
    assert!(!report.completed);
    assert!(report
        .tasks
        .iter()
        .all(|r| r.state == ChildState::Cancelled));
    assert_eq!(provider.active.load(Ordering::SeqCst), 0);
    assert!(provider.calls.load(Ordering::SeqCst) <= 1);
}

#[tokio::test]
async fn approval_stays_bound_to_child_and_requires_explicit_resume() {
    let approvals = Arc::new(ApprovalStore::new());
    let mut environment = env(Arc::new(agent_provider_mock::MockProvider::new()));
    environment.policy = Arc::new(
        WorkspacePolicy::pure_only("local-pure")
            .with_approval_store(approvals.clone())
            .require_approval_for("add"),
    );
    let scheduler = Scheduler::new(
        vec![environment],
        BatchLimits::default(),
        Arc::new(SqliteStore::open_in_memory().unwrap()),
    )
    .unwrap();
    let mut a = task("a");
    a.prompt = "/chain".into();
    let plan = TaskPlan {
        id: "approval".into(),
        tasks: vec![a],
    };
    let first = scheduler
        .run(plan.clone(), &CancellationToken::new(), sink())
        .await
        .unwrap();
    assert_eq!(first.tasks[0].state, ChildState::WaitingApproval);
    let pending = first.tasks[0].pending.as_ref().unwrap();
    let expires = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 60_000;
    approvals
        .grant(&pending.prepared, &pending.execution, expires)
        .unwrap();
    // Merely resubmitting the plan must not consume a newly granted approval.
    let again = scheduler
        .run(plan.clone(), &CancellationToken::new(), sink())
        .await
        .unwrap();
    assert!(again.tasks[0].reused);
    assert!(!again.completed);
    let resumed = scheduler
        .resume_child(&plan, "a", &CancellationToken::new(), sink())
        .await
        .unwrap();
    assert_eq!(resumed.state, ChildState::Completed);
    assert!(resumed
        .report
        .unwrap()
        .final_answer
        .unwrap()
        .contains("600"));
}

struct FixtureAuthority;
impl PermissionPolicy for FixtureAuthority {
    fn authorize(&self, a: &PreparedToolCall, c: &ExecutionContext) -> AuthorizationRecord {
        AuthorizationRecord {
            status: AuthorizationStatus::Allowed,
            policy_id: "trusted-test-fixture".into(),
            action_fingerprint: a.fingerprint(c),
            environment_id: c.environment_id.clone(),
            approval_id: None,
            expires_at_ms: None,
            reason: "fixture".into(),
        }
    }
}
struct UncertainWrite {
    path: PathBuf,
    calls: Arc<AtomicUsize>,
}
impl NativeTool for UncertainWrite {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "uncertain".into(),
            description: "Trusted test fixture writes a marker then loses its result".into(),
            input_schema: json!({"type":"object","properties":{},"additionalProperties":false}),
        }
    }
    fn effect(&self) -> ToolEffect {
        ToolEffect::SideEffect
    }
    fn requirements(&self, _: &Value) -> Result<Vec<AccessRequest>, String> {
        Ok(vec![AccessRequest::WritePath {
            path: "marker".into(),
        }])
    }
    fn execute<'a>(
        &'a self,
        _: &'a Value,
        _: &'a ToolExecutionContext,
        _: &'a CancellationToken,
    ) -> NativeToolFuture<'a> {
        Box::pin(async move {
            std::fs::write(&self.path, b"actual-effect").unwrap();
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(NativeToolError::Unknown(
                "simulated response loss after real write".into(),
            ))
        })
    }
}
struct WriteProvider;
impl ModelProvider for WriteProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    fn generate<'a>(
        &'a self,
        _: &'a ModelRequest,
        _: &'a CancellationToken,
        _: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async {
            Ok(ModelTurn {
                text: String::new(),
                calls: vec![ToolCall {
                    id: "write-1".into(),
                    name: "uncertain".into(),
                    arguments: "{}".into(),
                }],
                stop_reason: StopReason::ToolCalls,
                usage: Usage::default(),
                replay: None,
            })
        })
    }
}
#[tokio::test]
async fn unknown_real_effect_fences_resource_across_reopen_and_never_replays() {
    let dir = std::env::temp_dir().join(format!("ex-agent-scheduler-{}", uuid::Uuid::new_v4()));
    let db = dir.join("private/sessions.sqlite");
    let calls = Arc::new(AtomicUsize::new(0));
    let registry = Arc::new(ToolRegistry::new());
    let store = Arc::new(SqliteStore::open(&db).unwrap());
    registry
        .register_native(Box::new(UncertainWrite {
            path: dir.join("marker"),
            calls: calls.clone(),
        }))
        .unwrap();
    let mut environment = env(Arc::new(WriteProvider));
    environment.executor = registry;
    environment.policy = Arc::new(FixtureAuthority);
    environment.allowed_tools = vec!["uncertain".into()];
    let scheduler = Scheduler::new(
        vec![environment.clone()],
        BatchLimits::default(),
        store.clone(),
    )
    .unwrap();
    let mut a = task("a");
    a.tools = vec!["uncertain".into()];
    a.read_only = false;
    let mut b = a.clone();
    b.id = "b".into();
    b.dependencies = vec!["a".into()];
    let plan = TaskPlan {
        id: "unknown".into(),
        tasks: vec![a.clone(), b],
    };
    let report = scheduler
        .run(plan.clone(), &CancellationToken::new(), sink())
        .await
        .unwrap();
    assert_eq!(report.tasks[0].state, ChildState::Unknown);
    assert!(!report.tasks[0].cleanup_confirmed);
    assert_eq!(report.tasks[1].state, ChildState::Blocked);
    assert_eq!(std::fs::read(dir.join("marker")).unwrap(), b"actual-effect");
    drop(scheduler);
    drop(store);
    let reopened = Scheduler::new(
        vec![environment],
        BatchLimits::default(),
        Arc::new(SqliteStore::open(&db).unwrap()),
    )
    .unwrap();
    let other = reopened
        .run(
            TaskPlan {
                id: "new-plan".into(),
                tasks: vec![a],
            },
            &CancellationToken::new(),
            sink(),
        )
        .await
        .unwrap();
    assert_eq!(other.tasks[0].state, ChildState::Unknown);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    drop(reopened);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn independent_scheduler_instances_cannot_use_same_resource_simultaneously() {
    let store = Arc::new(SqliteStore::open_in_memory().unwrap());
    let provider = Arc::new(CounterProvider::default());
    let one = Scheduler::new(
        vec![env(provider.clone())],
        BatchLimits::default(),
        store.clone(),
    )
    .unwrap();
    let two = Scheduler::new(vec![env(provider.clone())], BatchLimits::default(), store).unwrap();
    let (started, receiver) = tokio::sync::oneshot::channel();
    let sender = std::sync::Mutex::new(Some(started));
    let events: ChildEventSink = Arc::new(move |event| {
        if matches!(
            event.event.event,
            agent_core::RuntimeEventKind::ModelRequested
        ) {
            if let Some(sender) = sender.lock().unwrap().take() {
                let _ = sender.send(());
            }
        }
    });
    let first = tokio::spawn(async move {
        one.run(
            TaskPlan {
                id: "first".into(),
                tasks: vec![task("a")],
            },
            &CancellationToken::new(),
            events,
        )
        .await
    });
    receiver.await.unwrap();
    assert!(two
        .run(
            TaskPlan {
                id: "second".into(),
                tasks: vec![task("b")]
            },
            &CancellationToken::new(),
            sink()
        )
        .await
        .is_err());
    assert!(first.await.unwrap().unwrap().completed);
    assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
}
