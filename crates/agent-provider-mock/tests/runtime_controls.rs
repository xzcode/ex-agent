//! M18–M20 integration checks use only in-memory providers and pure fixture tools.
use agent_core::{
    CancellationToken, EventDelivery, ModelEventSink, ModelFuture, ModelProvider, PermissionPolicy,
    RunLimiter, RunStatus, Runtime, RuntimeConfig, RuntimeEventKind, ToolExecutor,
};
use agent_policy::WorkspacePolicy;
use agent_protocol::*;
use agent_tools::{NativeTool, NativeToolFuture, ToolRegistry};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Notify, Semaphore};

enum Step {
    Return(ModelTurn),
    Hang,
    Revoke {
        registry: Arc<ToolRegistry>,
        turn: ModelTurn,
    },
}
struct ScriptedProvider {
    steps: Mutex<VecDeque<Step>>,
    requests: Mutex<Vec<ModelRequest>>,
}
impl ScriptedProvider {
    fn new(steps: Vec<Step>) -> Self {
        Self {
            steps: Mutex::new(steps.into()),
            requests: Mutex::new(Vec::new()),
        }
    }
}
impl ModelProvider for ScriptedProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    fn generate<'a>(
        &'a self,
        request: &'a ModelRequest,
        _cancel: &'a CancellationToken,
        _events: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(request.clone());
            let step = self
                .steps
                .lock()
                .unwrap()
                .pop_front()
                .expect("fixture script exhausted");
            match step {
                Step::Return(turn) => Ok(turn),
                Step::Hang => std::future::pending().await,
                Step::Revoke { registry, turn } => {
                    registry.unregister("async_counter").unwrap();
                    Ok(turn)
                }
            }
        })
    }
}
fn final_turn() -> ModelTurn {
    ModelTurn {
        text: "finished".into(),
        calls: Vec::new(),
        stop_reason: StopReason::FinalAnswer,
        usage: Usage {
            input_tokens: Some(2),
            output_tokens: Some(1),
            total_tokens: Some(3),
            source: UsageSource::Reported,
            ..Usage::default()
        },
        replay: None,
    }
}
fn tool_turn() -> ModelTurn {
    ModelTurn {
        text: String::new(),
        calls: vec![ToolCall {
            id: "async-call".into(),
            name: "async_counter".into(),
            arguments: r#"{"n":1}"#.into(),
        }],
        stop_reason: StopReason::ToolCalls,
        ..final_turn()
    }
}
fn runtime(
    provider: Arc<dyn ModelProvider>,
    registry: Arc<ToolRegistry>,
    config: RuntimeConfig,
    session: &str,
) -> Runtime {
    Runtime::new(
        ModelRef {
            provider: ProviderKind::Mock,
            connection: "fixture".into(),
            model: "fixture".into(),
        },
        session.into(),
        None,
        provider,
        registry,
        config,
    )
    .unwrap()
}

struct ToolObservation {
    calls: AtomicUsize,
    active: AtomicUsize,
    started: Notify,
    gate: Semaphore,
}
struct ActiveCall<'a>(&'a AtomicUsize);
impl Drop for ActiveCall<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
struct AsyncCounter {
    observed: Arc<ToolObservation>,
    gated: bool,
}
impl NativeTool for AsyncCounter {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "async_counter".into(),
            description: "Pure async fixture; no files, processes or network.".into(),
            input_schema: json!({"type":"object","properties":{"n":{"type":"integer"}},"required":["n"],"additionalProperties":false}),
        }
    }
    fn effect(&self) -> ToolEffect {
        ToolEffect::Pure
    }
    fn execute<'a>(
        &'a self,
        args: &'a Value,
        _context: &'a ToolExecutionContext,
        _cancel: &'a CancellationToken,
    ) -> NativeToolFuture<'a> {
        Box::pin(async move {
            self.observed.calls.fetch_add(1, Ordering::SeqCst);
            self.observed.active.fetch_add(1, Ordering::SeqCst);
            let _active = ActiveCall(&self.observed.active);
            self.observed.started.notify_one();
            if self.gated {
                self.observed
                    .gate
                    .acquire()
                    .await
                    .expect("fixture gate stays open")
                    .forget();
            }
            tokio::task::yield_now().await;
            Ok(args.clone())
        })
    }
}
fn registry(gated: bool) -> (Arc<ToolRegistry>, Arc<ToolObservation>) {
    let registry = Arc::new(ToolRegistry::with_builtins());
    let observed = Arc::new(ToolObservation {
        calls: AtomicUsize::new(0),
        active: AtomicUsize::new(0),
        started: Notify::new(),
        gate: Semaphore::new(0),
    });
    registry
        .register_native(Box::new(AsyncCounter {
            observed: observed.clone(),
            gated,
        }))
        .unwrap();
    (registry, observed)
}
async fn started(observed: &ToolObservation) {
    tokio::time::timeout(Duration::from_secs(2), observed.started.notified())
        .await
        .expect("tool must reach its async wait");
}

#[tokio::test(flavor = "current_thread")]
async fn async_tool_yields_and_model_timeout_resume_reuses_completed_feedback() {
    let (registry, observed) = registry(true);
    let provider = Arc::new(ScriptedProvider::new(vec![
        Step::Return(tool_turn()),
        Step::Hang,
        Step::Return(final_turn()),
    ]));
    let mut runtime = runtime(
        provider.clone(),
        registry,
        RuntimeConfig {
            model_timeout_ms: Some(40),
            ..RuntimeConfig::default()
        },
        "async-model-resume",
    );
    let worker = tokio::spawn(async move {
        let report = runtime
            .run("use async tool", &CancellationToken::new(), &mut |_| {})
            .await;
        (runtime, report)
    });
    started(&observed).await;
    assert_eq!(observed.active.load(Ordering::SeqCst), 1);
    // This runs on the same single-thread executor while the tool is suspended.
    tokio::task::yield_now().await;
    observed.gate.add_permits(1);
    let (mut runtime, paused) = tokio::time::timeout(Duration::from_secs(2), worker)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(paused.status, RunStatus::Stopped);
    assert_eq!(paused.reason, "model_timeout");
    assert_eq!(paused.stats.tool_successes, 1);
    assert_eq!(paused.stats.attempts, 2);
    assert!(runtime.has_pending_run());
    assert_eq!(observed.calls.load(Ordering::SeqCst), 1);
    assert_eq!(observed.active.load(Ordering::SeqCst), 0);
    let completed = runtime.resume(&CancellationToken::new(), &mut |_| {}).await;
    assert_eq!(completed.status, RunStatus::Completed);
    assert_eq!(completed.run_id, paused.run_id);
    assert_eq!(completed.stats.attempts, 3);
    assert_eq!(completed.stats.tool_successes, 1);
    assert_eq!(
        observed.calls.load(Ordering::SeqCst),
        1,
        "resume must not rerun a completed tool"
    );
    assert!(!runtime.has_pending_run());
    let requests = provider.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[1], requests[2],
        "timed-out model request must resume with identical completed tool feedback"
    );
    assert!(
        matches!(requests[2].history.last(),Some(ConversationItem::ToolResult {result}) if !result.is_error)
    );
}

#[tokio::test]
async fn cancelling_or_timing_out_a_pure_tool_drops_its_future_and_resume_does_not_repeat_it() {
    for cancel_during_tool in [true, false] {
        let (registry, observed) = registry(true);
        let provider = Arc::new(ScriptedProvider::new(vec![
            Step::Return(tool_turn()),
            Step::Return(final_turn()),
        ]));
        let config = RuntimeConfig {
            tool_timeout_ms: Some(if cancel_during_tool { 2_000 } else { 40 }),
            ..RuntimeConfig::default()
        };
        let mut runtime = runtime(
            provider.clone(),
            registry,
            config,
            if cancel_during_tool {
                "cancel-tool"
            } else {
                "timeout-tool"
            },
        );
        let cancellation = CancellationToken::new();
        let cancel = cancellation.clone();
        let worker = tokio::spawn(async move {
            let report = runtime
                .run("wait for tool", &cancellation, &mut |_| {})
                .await;
            (runtime, report)
        });
        started(&observed).await;
        if cancel_during_tool {
            cancel.cancel();
        }
        let (mut runtime, paused) = tokio::time::timeout(Duration::from_secs(2), worker)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            paused.status,
            if cancel_during_tool {
                RunStatus::Cancelled
            } else {
                RunStatus::Stopped
            }
        );
        if !cancel_during_tool {
            assert_eq!(paused.reason, "tool_timeout");
        }
        assert!(runtime.has_pending_run());
        assert_eq!(observed.calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            observed.active.load(Ordering::SeqCst),
            0,
            "cancellation must drop an uncooperative async fixture"
        );
        let completed = runtime.resume(&CancellationToken::new(), &mut |_| {}).await;
        assert_eq!(completed.status, RunStatus::Completed);
        assert_eq!(completed.stats.tool_failures, 1);
        assert_eq!(completed.stats.tool_successes, 0);
        assert_eq!(observed.calls.load(Ordering::SeqCst), 1);
        let requests = provider.requests.lock().unwrap();
        assert!(
            matches!(requests.last().unwrap().history.last(),Some(ConversationItem::ToolResult {result}) if result.is_error)
        );
    }
}

struct ObservedPolicy {
    policy: WorkspacePolicy,
    action: Mutex<Option<(PreparedToolCall, ExecutionContext)>>,
}
impl PermissionPolicy for ObservedPolicy {
    fn authorize(
        &self,
        action: &PreparedToolCall,
        context: &ExecutionContext,
    ) -> AuthorizationRecord {
        *self.action.lock().unwrap() = Some((action.clone(), context.clone()));
        self.policy.authorize(action, context)
    }
}
#[tokio::test]
async fn approval_pause_requires_exact_host_grant_and_live_events_remain_correlated() {
    let (registry, observed) = registry(false);
    let provider = Arc::new(ScriptedProvider::new(vec![
        Step::Return(tool_turn()),
        Step::Return(final_turn()),
    ]));
    let policy = Arc::new(ObservedPolicy {
        policy: WorkspacePolicy::pure_only("approval-env").require_approval_for("async_counter"),
        action: Mutex::new(None),
    });
    let mut runtime = runtime(
        provider.clone(),
        registry.clone(),
        RuntimeConfig::default(),
        "approval-resume",
    )
    .with_policy(policy.clone(), "approval-env".into(), None)
    .unwrap();
    let mut subscriber = runtime.subscribe();
    let mut events = Vec::new();
    let paused = runtime
        .run(
            "execute reviewed action",
            &CancellationToken::new(),
            &mut |event| events.push(event),
        )
        .await;
    assert_eq!(paused.reason, "approval_required");
    assert!(runtime.has_pending_run());
    assert_eq!(paused.stats.tool_attempts, 0);
    assert_eq!(observed.calls.load(Ordering::SeqCst), 0);
    let (action, context) = policy.action.lock().unwrap().clone().unwrap();
    let expires_at_ms = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
        + 60_000;
    let mut changed_call = action.call.clone();
    changed_call.arguments = r#"{"n":2}"#.into();
    let different_action = registry
        .prepare(&changed_call, &registry.snapshot(None).unwrap())
        .unwrap();
    policy
        .policy
        .approval_store()
        .grant(&different_action, &context, expires_at_ms)
        .unwrap();
    let still_paused = runtime
        .resume(&CancellationToken::new(), &mut |event| events.push(event))
        .await;
    assert_eq!(still_paused.reason, "approval_required");
    assert_eq!(observed.calls.load(Ordering::SeqCst), 0);
    policy
        .policy
        .approval_store()
        .grant(&action, &context, expires_at_ms)
        .unwrap();
    let completed = runtime
        .resume(&CancellationToken::new(), &mut |event| events.push(event))
        .await;
    assert_eq!(completed.status, RunStatus::Completed);
    assert_eq!(completed.run_id, paused.run_id);
    assert_eq!(completed.stats.tool_successes, 1);
    assert_eq!(observed.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        provider.requests.lock().unwrap().len(),
        2,
        "approval pause must not reissue a model request"
    );
    assert!(events
        .iter()
        .any(|event| matches!(event.event, RuntimeEventKind::RunPaused { .. })));
    for event in &events {
        let EventDelivery::Event(delivered) =
            tokio::time::timeout(Duration::from_secs(2), subscriber.recv())
                .await
                .unwrap()
        else {
            panic!("small live stream should be available")
        };
        assert_eq!(delivered.session_id, event.session_id);
        assert_eq!(delivered.run_id, event.run_id);
        assert_eq!(delivered.sequence, event.sequence);
    }
    assert!(matches!(
        events.last().unwrap().event,
        RuntimeEventKind::RunFinished {
            status: RunStatus::Completed,
            ..
        }
    ));
}

#[tokio::test]
async fn approval_revoked_after_initial_authorization_is_rechecked_before_dispatch() {
    let (registry, observed) = registry(false);
    let provider = Arc::new(ScriptedProvider::new(vec![
        Step::Return(tool_turn()),
        Step::Return(final_turn()),
    ]));
    let policy = Arc::new(ObservedPolicy {
        policy: WorkspacePolicy::pure_only("approval-env").require_approval_for("async_counter"),
        action: Mutex::new(None),
    });
    let mut runtime = runtime(
        provider,
        registry,
        RuntimeConfig::default(),
        "revoked-approval",
    )
    .with_policy(policy.clone(), "approval-env".into(), None)
    .unwrap();
    let paused = runtime
        .run(
            "request exact approval",
            &CancellationToken::new(),
            &mut |_| {},
        )
        .await;
    assert_eq!(paused.reason, "approval_required");
    let (action, context) = policy.action.lock().unwrap().clone().unwrap();
    let expires_at_ms = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
        + 60_000;
    let grant = policy
        .policy
        .approval_store()
        .grant(&action, &context, expires_at_ms)
        .unwrap();
    let mut revoked = false;
    let mut decisions = Vec::new();
    let report = runtime
        .resume(&CancellationToken::new(), &mut |event| {
            if let RuntimeEventKind::AuthorizationChecked { authorization, .. } = event.event {
                decisions.push(authorization.status);
                if !revoked && authorization.status == AuthorizationStatus::Allowed {
                    assert!(policy.policy.approval_store().revoke(grant.id()).unwrap());
                    revoked = true;
                }
            }
        })
        .await;
    assert!(revoked);
    assert_eq!(report.status, RunStatus::Completed);
    assert_eq!(report.stats.tool_failures, 1);
    assert_eq!(observed.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        decisions,
        vec![
            AuthorizationStatus::Allowed,
            AuthorizationStatus::ApprovalRequired
        ]
    );
    assert!(runtime
        .history()
        .iter()
        .any(|item| matches!(item, ConversationItem::ToolResult { result } if result.is_error)));
}

#[tokio::test]
async fn discovery_does_not_activate_or_dispatch_an_unexposed_tool() {
    let (registry, observed) = registry(false);
    let provider = Arc::new(ScriptedProvider::new(vec![
        Step::Return(tool_turn()),
        Step::Return(final_turn()),
    ]));
    let mut runtime = runtime(
        provider.clone(),
        registry,
        RuntimeConfig::default(),
        "active-only",
    );
    runtime.activate_tools(vec!["add".into()]).unwrap();
    assert_eq!(runtime.discover_tools("async_counter").len(), 1);
    assert!(!runtime.active_tools().unwrap().contains("async_counter"));
    let report = runtime
        .run(
            "model invents an unexposed tool",
            &CancellationToken::new(),
            &mut |_| {},
        )
        .await;
    assert_eq!(report.status, RunStatus::Completed);
    assert_eq!(report.stats.tool_failures, 1);
    assert_eq!(observed.calls.load(Ordering::SeqCst), 0);
    let requests = provider.requests.lock().unwrap();
    assert_eq!(
        requests[0]
            .tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        vec!["add"]
    );
    assert!(
        matches!(requests[1].history.last(),Some(ConversationItem::ToolResult {result}) if result.is_error)
    );
}

#[tokio::test]
async fn registry_revocation_while_model_is_generating_rejects_its_frozen_snapshot() {
    let (registry, observed) = registry(false);
    let provider = Arc::new(ScriptedProvider::new(vec![
        Step::Revoke {
            registry: registry.clone(),
            turn: tool_turn(),
        },
        Step::Return(final_turn()),
    ]));
    let mut runtime = runtime(
        provider.clone(),
        registry,
        RuntimeConfig::default(),
        "revoked-active",
    );
    let report = runtime
        .run(
            "tool changes after request",
            &CancellationToken::new(),
            &mut |_| {},
        )
        .await;
    assert_eq!(report.status, RunStatus::Completed);
    assert_eq!(report.stats.tool_failures, 1);
    assert_eq!(observed.calls.load(Ordering::SeqCst), 0);
    let requests = provider.requests.lock().unwrap();
    assert!(requests[0]
        .tools
        .iter()
        .any(|tool| tool.name == "async_counter"));
    assert!(!requests[1]
        .tools
        .iter()
        .any(|tool| tool.name == "async_counter"));
    assert!(
        matches!(requests[1].history.last(),Some(ConversationItem::ToolResult {result}) if result.is_error)
    );
}

struct ConcurrentProvider {
    calls: AtomicUsize,
    current: AtomicUsize,
    peak: AtomicUsize,
    entered: Notify,
    gate: Semaphore,
}
impl ModelProvider for ConcurrentProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    fn generate<'a>(
        &'a self,
        _request: &'a ModelRequest,
        _cancel: &'a CancellationToken,
        _events: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let current = self.current.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(current, Ordering::SeqCst);
            let _active = ActiveCall(&self.current);
            self.entered.notify_one();
            self.gate.acquire().await.unwrap().forget();
            Ok(final_turn())
        })
    }
}
#[tokio::test(flavor = "current_thread")]
async fn shared_run_limiter_bounds_runtimes_and_cancelled_waiters_never_contact_provider() {
    let provider = Arc::new(ConcurrentProvider {
        calls: AtomicUsize::new(0),
        current: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
        entered: Notify::new(),
        gate: Semaphore::new(0),
    });
    let limiter = RunLimiter::new(1).unwrap();
    let build = |session| {
        runtime(
            provider.clone(),
            Arc::new(ToolRegistry::with_builtins()),
            RuntimeConfig::default(),
            session,
        )
        .with_limiter(limiter.clone())
    };
    let mut first = build("limiter-first");
    let first = tokio::spawn(async move {
        first
            .run("first", &CancellationToken::new(), &mut |_| {})
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), provider.entered.notified())
        .await
        .unwrap();
    let mut cancelled = build("limiter-cancelled");
    let cancellation = CancellationToken::new();
    let cancel = cancellation.clone();
    let queued = Arc::new(Notify::new());
    let queued_signal = queued.clone();
    let waiter = tokio::spawn(async move {
        queued_signal.notify_one();
        let mut events = Vec::new();
        let report = cancelled
            .run("cancel while queued", &cancellation, &mut |event| {
                events.push(event)
            })
            .await;
        (cancelled, report, events)
    });
    queued.notified().await;
    assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
    cancel.cancel();
    let (cancelled, report, events) = waiter.await.unwrap();
    assert_eq!(report.status, RunStatus::Cancelled);
    assert_eq!(report.stats.attempts, 0);
    assert!(!cancelled.has_pending_run());
    assert!(events.is_empty());
    let mut second = build("limiter-second");
    let queued = Arc::new(Notify::new());
    let queued_signal = queued.clone();
    let second = tokio::spawn(async move {
        queued_signal.notify_one();
        second
            .run("second", &CancellationToken::new(), &mut |_| {})
            .await
    });
    queued.notified().await;
    assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
    provider.gate.add_permits(2);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), first)
            .await
            .unwrap()
            .unwrap()
            .status,
        RunStatus::Completed
    );
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), second)
            .await
            .unwrap()
            .unwrap()
            .status,
        RunStatus::Completed
    );
    assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
    assert_eq!(provider.peak.load(Ordering::SeqCst), 1);
    assert_eq!(provider.current.load(Ordering::SeqCst), 0);
}
