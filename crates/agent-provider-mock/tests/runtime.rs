use agent_core::{
    CancellationToken, ModelEventSink, ModelFuture, ModelProvider, RunStatus, Runtime,
    RuntimeConfig, RuntimeEventKind, SwitchPolicy, ToolExecutor, ToolFuture,
};
use agent_protocol::*;
use agent_provider_mock::MockProvider;
use agent_tools::ToolRegistry;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Default)]
struct RecordingExecutor {
    registry: ToolRegistry,
    calls: Mutex<Vec<ToolCall>>,
    preparations: Mutex<Vec<ToolCall>>,
}
impl RecordingExecutor {
    fn builtins() -> Self {
        Self {
            registry: ToolRegistry::with_builtins(),
            calls: Mutex::new(Vec::new()),
            preparations: Mutex::new(Vec::new()),
        }
    }
    fn calls(&self) -> Vec<ToolCall> {
        self.calls.lock().unwrap().clone()
    }
}
impl ToolExecutor for RecordingExecutor {
    fn catalog(&self) -> Vec<ToolDescriptor> {
        self.registry.catalog()
    }
    fn snapshot(&self, names: Option<&[String]>) -> Result<ActiveToolSet, ModelError> {
        self.registry.snapshot(names)
    }
    fn prepare(
        &self,
        call: &ToolCall,
        active: &ActiveToolSet,
    ) -> Result<PreparedToolCall, ToolResult> {
        self.preparations.lock().unwrap().push(call.clone());
        self.registry.prepare(call, active)
    }
    fn execute<'a>(
        &'a self,
        call: &'a PreparedToolCall,
        context: &'a ToolExecutionContext,
        cancellation: &'a CancellationToken,
    ) -> ToolFuture<'a> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(call.call.clone());
            ToolExecutor::execute(&self.registry, call, context, cancellation).await
        })
    }
}

struct ObservedMock {
    provider: MockProvider,
    requests: Mutex<Vec<ModelRequest>>,
}
impl ObservedMock {
    fn new() -> Self {
        Self {
            provider: MockProvider::new(),
            requests: Mutex::new(Vec::new()),
        }
    }
}
impl ModelProvider for ObservedMock {
    fn capabilities(&self) -> ProviderCapabilities {
        self.provider.capabilities()
    }
    fn generate<'a>(
        &'a self,
        request: &'a ModelRequest,
        cancel: &'a CancellationToken,
        events: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(request.clone());
            self.provider.generate(request, cancel, events).await
        })
    }
}

fn model(connection: &str) -> ModelRef {
    ModelRef {
        provider: ProviderKind::Mock,
        connection: connection.into(),
        model: "mock".into(),
    }
}
fn config() -> RuntimeConfig {
    RuntimeConfig {
        retry_base_ms: 0,
        ..Default::default()
    }
}
fn build_runtime(
    provider: Arc<dyn ModelProvider>,
    executor: Arc<dyn ToolExecutor>,
    config: RuntimeConfig,
) -> Runtime {
    Runtime::new(
        model("local"),
        "test-session".into(),
        Some("Use pure tools.".into()),
        provider,
        executor,
        config,
    )
    .unwrap()
}
fn mock_runtime(config: RuntimeConfig) -> (Runtime, Arc<ObservedMock>, Arc<RecordingExecutor>) {
    let provider = Arc::new(ObservedMock::new());
    let executor = Arc::new(RecordingExecutor::builtins());
    (
        build_runtime(provider.clone(), executor.clone(), config),
        provider,
        executor,
    )
}

#[tokio::test]
async fn dependent_chain_uses_tool_feedback_and_orders_correlated_events() {
    let (mut runtime, _, executor) = mock_runtime(config());
    let mut events = Vec::new();
    let report = runtime
        .run("/chain", &CancellationToken::new(), &mut |event| {
            events.push(event)
        })
        .await;
    assert_eq!(report.status, RunStatus::Completed);
    assert_eq!(report.final_answer.as_deref(), Some("结果：600"));
    assert_eq!(report.stats.attempts, 3);
    assert_eq!(report.stats.tool_successes, 2);
    assert_eq!(report.stats.reported_total_tokens, 90);
    let calls = executor.calls();
    assert_eq!(
        calls.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        vec!["add", "multiply"]
    );
    assert_eq!(
        serde_json::from_str::<Value>(&calls[1].arguments).unwrap(),
        json!({"a":300,"b":2})
    );
    assert_ne!(calls[0].id, calls[1].id);
    for (index, event) in events.iter().enumerate() {
        assert_eq!(event.sequence, index as u64 + 1);
        assert_eq!(event.run_id, report.run_id);
        assert_eq!(event.session_id, report.session_id);
    }
    assert!(matches!(
        events.first().unwrap().event,
        RuntimeEventKind::RunStarted
    ));
    assert!(matches!(
        events.last().unwrap().event,
        RuntimeEventKind::RunFinished {
            status: RunStatus::Completed,
            ..
        }
    ));
    assert_eq!(runtime.history().len(), 6);
}

#[tokio::test]
async fn invalid_arguments_return_error_feedback_then_recover() {
    let (mut runtime, provider, executor) = mock_runtime(config());
    let report = runtime
        .run("/recover", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Completed);
    assert_eq!(report.final_answer.as_deref(), Some("错误修正后：300"));
    assert_eq!(report.stats.attempts, 3);
    assert_eq!(report.stats.tool_attempts, 2);
    assert_eq!(report.stats.tool_failures, 1);
    assert_eq!(report.stats.tool_successes, 1);
    assert_eq!(executor.preparations.lock().unwrap().len(), 2);
    assert_eq!(
        executor.calls().len(),
        1,
        "invalid arguments must fail during prepare without dispatching the tool"
    );
    let requests = provider.requests.lock().unwrap();
    assert!(
        matches!(requests[1].history.last(),Some(ConversationItem::ToolResult {result}) if result.is_error)
    );
    assert!(
        matches!(requests[2].history.last(),Some(ConversationItem::ToolResult {result}) if !result.is_error && result.output["value"]==300)
    );
}

#[tokio::test]
async fn request_retry_after_tool_preserves_history_without_reexecution() {
    let (mut runtime, provider, executor) = mock_runtime(config());
    let report = runtime
        .run("/retry-after-tool", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Completed);
    assert_eq!(report.final_answer.as_deref(), Some("结果：600"));
    assert_eq!(report.stats.attempts, 4);
    assert_eq!(report.stats.retries, 1);
    assert_eq!(report.stats.tool_attempts, 2);
    assert_eq!(report.stats.reported_total_tokens, 90);
    assert_eq!(report.stats.unreported_attempts, 1);
    assert_eq!(executor.calls().len(), 2);
    let requests = provider.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert_eq!(
        requests[1], requests[2],
        "retry must resend the same post-tool context"
    );
}

#[tokio::test]
async fn request_limit_stops_before_a_tool_without_room_for_feedback() {
    for limit in [1, 3] {
        let (mut runtime, _, executor) = mock_runtime(RuntimeConfig {
            max_attempts: limit,
            ..config()
        });
        let report = runtime
            .run("/loop", &CancellationToken::new(), &mut |_| {})
            .await;
        assert_eq!(report.status, RunStatus::Stopped);
        assert_eq!(report.reason, "max_attempts");
        assert_eq!(report.stats.attempts, limit);
        assert_eq!(report.stats.tool_attempts, limit - 1);
        assert_eq!(executor.calls().len() as u64, limit - 1);
        assert!(runtime.history().is_empty());
        assert_eq!(runtime.session_stats().reported_total_tokens, limit * 30);
    }
}

#[tokio::test]
async fn retry_budget_request_budget_and_quota_have_distinct_effects() {
    for (prompt, settings, status, attempts, retries) in [
        (
            "/retry-exhausted",
            RuntimeConfig {
                max_retries: 2,
                ..config()
            },
            RunStatus::Failed,
            3,
            2,
        ),
        (
            "/retry-exhausted",
            RuntimeConfig {
                max_attempts: 2,
                max_retries: 100,
                ..config()
            },
            RunStatus::Stopped,
            2,
            1,
        ),
        (
            "/retry",
            RuntimeConfig {
                max_retries: 0,
                ..config()
            },
            RunStatus::Failed,
            1,
            0,
        ),
        ("/quota", config(), RunStatus::Failed, 1, 0),
    ] {
        let (mut runtime, _, executor) = mock_runtime(settings);
        let report = runtime
            .run(prompt, &CancellationToken::new(), &mut |_| {})
            .await;
        assert_eq!(report.status, status, "{prompt}");
        assert_eq!(report.stats.attempts, attempts);
        assert_eq!(report.stats.retries, retries);
        assert_eq!(report.stats.tool_attempts, 0);
        assert!(executor.calls().is_empty());
    }
}

#[tokio::test]
async fn duplicate_call_is_never_executed_twice_even_when_history_rolls_back() {
    let (mut runtime, _, executor) = mock_runtime(config());
    let report = runtime
        .run("/duplicate", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Failed);
    assert_eq!(report.reason, "duplicate_or_invalid_tool_call_id");
    assert_eq!(report.stats.attempts, 2);
    assert_eq!(report.stats.tool_attempts, 1);
    assert_eq!(executor.calls().len(), 1);
    assert!(runtime.history().is_empty());
    assert_eq!(
        runtime.session_stats().tool_successes,
        1,
        "context rollback is not execution rollback"
    );
}

#[tokio::test]
async fn unexposed_tool_is_denied_before_the_executor_and_error_is_returned() {
    let (mut runtime, provider, executor) = mock_runtime(config());
    let report = runtime
        .run("/unknown", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Completed);
    assert_eq!(report.stats.attempts, 2);
    assert_eq!(report.stats.tool_failures, 1);
    assert!(
        executor.calls().is_empty(),
        "unexposed call must not reach the executor"
    );
    let requests = provider.requests.lock().unwrap();
    assert!(
        matches!(requests[1].history.last(),Some(ConversationItem::ToolResult {result}) if result.is_error && result.name=="unexposed_tool")
    );
}

#[tokio::test]
async fn refusal_output_limit_and_incomplete_response_are_not_successes() {
    for (prompt, status, reason) in [
        ("/refuse", RunStatus::Refused, "model_refused"),
        ("/truncated", RunStatus::Stopped, "output_limit"),
        ("/incomplete", RunStatus::Stopped, "incomplete_response"),
    ] {
        let (mut runtime, _, executor) = mock_runtime(config());
        let report = runtime
            .run(prompt, &CancellationToken::new(), &mut |_| {})
            .await;
        assert_eq!(report.status, status);
        assert_eq!(report.reason, reason);
        assert!(report.final_answer.is_none());
        assert_eq!(report.stats.attempts, 1);
        assert_eq!(report.stats.reported_total_tokens, 30);
        assert!(executor.calls().is_empty());
        assert!(runtime.history().is_empty());
    }
}

#[tokio::test]
async fn unknown_usage_stops_before_tools_under_an_explicit_token_budget() {
    let (mut runtime, _, executor) = mock_runtime(RuntimeConfig {
        max_reported_tokens: Some(100),
        ..config()
    });
    let report = runtime
        .run("/missing-usage", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Stopped);
    assert_eq!(report.reason, "usage_unknown_under_token_budget");
    assert_eq!(report.stats.unreported_attempts, 1);
    assert_eq!(report.stats.attempts, 1);
    assert!(executor.calls().is_empty());
}

#[tokio::test]
async fn final_report_can_cross_reported_threshold_but_cannot_start_more_work() {
    let settings = RuntimeConfig {
        max_reported_tokens: Some(20),
        max_output_tokens: Some(100),
        ..config()
    };
    let (mut runtime, provider, executor) = mock_runtime(settings.clone());
    let report = runtime
        .run("hello", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Completed);
    assert_eq!(report.stats.reported_total_tokens, 30);
    assert_eq!(
        provider.requests.lock().unwrap()[0]
            .options
            .max_output_tokens,
        Some(20)
    );
    assert!(executor.calls().is_empty());
    let (mut runtime, _, executor) = mock_runtime(settings);
    let report = runtime
        .run("/chain", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Stopped);
    assert_eq!(report.reason, "reported_token_budget");
    assert_eq!(report.stats.attempts, 1);
    assert!(executor.calls().is_empty());
}

struct HangingProvider {
    entered: Arc<tokio::sync::Notify>,
    usages: Vec<Usage>,
}
impl ModelProvider for HangingProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    fn generate<'a>(
        &'a self,
        _: &'a ModelRequest,
        _: &'a CancellationToken,
        events: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            events(ModelEvent::Started);
            for usage in &self.usages {
                events(ModelEvent::UsageUpdated {
                    usage: usage.clone(),
                });
            }
            self.entered.notify_one();
            std::future::pending().await
        })
    }
}

#[tokio::test]
async fn cancellation_stops_before_request_and_during_an_uncooperative_provider() {
    let (mut runtime, provider, _) = mock_runtime(config());
    let cancel = CancellationToken::new();
    cancel.cancel();
    let report = runtime.run("/chain", &cancel, &mut |_| {}).await;
    assert_eq!(report.status, RunStatus::Cancelled);
    assert_eq!(report.stats.attempts, 0);
    assert!(provider.requests.lock().unwrap().is_empty());
    let entered = Arc::new(tokio::sync::Notify::new());
    let executor = Arc::new(RecordingExecutor::builtins());
    let mut runtime = build_runtime(
        Arc::new(HangingProvider {
            entered: entered.clone(),
            usages: Vec::new(),
        }),
        executor.clone(),
        config(),
    );
    let cancel = CancellationToken::new();
    let task_cancel = cancel.clone();
    let task = tokio::spawn(async move { runtime.run("wait", &task_cancel, &mut |_| {}).await });
    tokio::time::timeout(Duration::from_secs(2), entered.notified())
        .await
        .unwrap();
    cancel.cancel();
    let report = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(report.status, RunStatus::Cancelled);
    assert_eq!(report.stats.attempts, 1);
    assert!(executor.calls().is_empty());
}

#[tokio::test]
async fn cancellation_keeps_last_usage_snapshot_and_marks_it_incomplete() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let executor = Arc::new(RecordingExecutor::builtins());
    let usages = [1, 5]
        .into_iter()
        .map(|output| Usage {
            input_tokens: Some(10),
            output_tokens: Some(output),
            total_tokens: Some(10 + output),
            source: UsageSource::Reported,
            ..Default::default()
        })
        .collect();
    let mut runtime = build_runtime(
        Arc::new(HangingProvider {
            entered: entered.clone(),
            usages,
        }),
        executor.clone(),
        config(),
    );
    let cancel = CancellationToken::new();
    let task_cancel = cancel.clone();
    let task = tokio::spawn(async move { runtime.run("wait", &task_cancel, &mut |_| {}).await });
    tokio::time::timeout(Duration::from_secs(2), entered.notified())
        .await
        .unwrap();
    cancel.cancel();
    let report = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(report.status, RunStatus::Cancelled);
    assert_eq!(report.stats.attempts, 1);
    assert_eq!(report.stats.reported_input_tokens, 10);
    assert_eq!(report.stats.reported_output_tokens, 5);
    assert_eq!(
        report.stats.reported_total_tokens, 15,
        "cumulative snapshots must replace earlier counters"
    );
    assert_eq!(report.stats.incomplete_usage_attempts, 1);
    assert_eq!(report.stats.unreported_attempts, 0);
    assert!(executor.calls().is_empty());
}

struct ScriptedProvider {
    turns: Mutex<VecDeque<ModelTurn>>,
    requests: Mutex<Vec<ModelRequest>>,
    scoped_replay: bool,
    capabilities: ProviderCapabilities,
}
impl ScriptedProvider {
    fn new(turns: Vec<ModelTurn>, scoped_replay: bool) -> Self {
        Self {
            turns: Mutex::new(turns.into()),
            requests: Mutex::new(Vec::new()),
            scoped_replay,
            capabilities: ProviderCapabilities {
                parallel_tool_calls: true,
                ..Default::default()
            },
        }
    }
    fn with_capabilities(mut self, capabilities: ProviderCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }
}
impl ModelProvider for ScriptedProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities.clone()
    }
    fn generate<'a>(
        &'a self,
        request: &'a ModelRequest,
        _: &'a CancellationToken,
        _: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(request.clone());
            let mut turn = self
                .turns
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| ModelError::new(ErrorKind::Protocol, "script exhausted"))?;
            if self.scoped_replay {
                turn.replay = Some(ProviderReplay {
                    scope: request.replay_scope("script/v1"),
                    payload: json!({"opaque":"original-vendor-replay"}),
                });
            }
            Ok(turn)
        })
    }
}
fn turn(reason: StopReason, calls: Vec<ToolCall>, text: &str) -> ModelTurn {
    ModelTurn {
        text: text.into(),
        calls,
        stop_reason: reason,
        usage: Usage {
            input_tokens: Some(20),
            output_tokens: Some(10),
            total_tokens: Some(30),
            source: UsageSource::Reported,
            ..Default::default()
        },
        replay: None,
    }
}
fn add_call(id: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: "add".into(),
        arguments: "{\"a\":100,\"b\":200}".into(),
    }
}

#[tokio::test]
async fn visible_switch_transfers_only_user_and_final_text_without_vendor_replay() {
    let provider = Arc::new(ScriptedProvider::new(
        vec![
            turn(
                StopReason::ToolCalls,
                vec![add_call("switch-call")],
                "Intermediate tool commentary",
            ),
            turn(StopReason::FinalAnswer, vec![], "300"),
        ],
        true,
    ));
    let executor = Arc::new(RecordingExecutor::builtins());
    let mut runtime = build_runtime(provider, executor, config());
    assert_eq!(
        runtime
            .run("calculate", &CancellationToken::new(), &mut |_| {})
            .await
            .status,
        RunStatus::Completed
    );
    assert!(runtime
        .history()
        .iter()
        .any(|item| matches!(item,ConversationItem::Assistant {turn} if turn.replay.is_some())));
    let next = Arc::new(ScriptedProvider::new(
        vec![turn(StopReason::FinalAnswer, vec![], "continued")],
        false,
    ));
    let next_model = ModelRef {
        provider: ProviderKind::Gemini,
        connection: "new-connection".into(),
        model: "another-model".into(),
    };
    runtime
        .switch_provider(
            next_model.clone(),
            next.clone(),
            SwitchPolicy::VisibleConversation,
        )
        .unwrap();
    assert_eq!(runtime.model(), &next_model);
    assert_eq!(runtime.history().len(), 2);
    assert!(matches!(&runtime.history()[0],ConversationItem::User {text} if text=="calculate"));
    assert!(
        matches!(&runtime.history()[1],ConversationItem::Assistant {turn} if turn.text=="300" && turn.calls.is_empty() && turn.replay.is_none() && turn.usage.source==UsageSource::Unknown)
    );
    assert_eq!(
        runtime
            .run("continue", &CancellationToken::new(), &mut |_| {})
            .await
            .status,
        RunStatus::Completed
    );
    let requests = next.requests.lock().unwrap();
    let first = &requests[0];
    assert_eq!(first.history.len(), 3);
    assert!(!first
        .history
        .iter()
        .any(|item| matches!(item, ConversationItem::ToolResult { .. })));
    let encoded = serde_json::to_string(first).unwrap();
    assert!(!encoded.contains("original-vendor-replay"));
    assert!(!encoded.contains("switch-call"));
    assert!(!encoded.contains("Intermediate tool commentary"));
    assert_eq!(runtime.session_stats().attempts, 3);
}

#[tokio::test]
async fn reset_discards_context_but_preserves_costs_and_allows_fresh_unique_calls() {
    let (mut runtime, _, executor) = mock_runtime(config());
    assert_eq!(
        runtime
            .run("/chain", &CancellationToken::new(), &mut |_| {})
            .await
            .status,
        RunStatus::Completed
    );
    runtime.reset_context().unwrap();
    assert!(runtime.history().is_empty());
    assert_eq!(runtime.session_stats().attempts, 3);
    assert_eq!(runtime.session_stats().reported_total_tokens, 90);
    let second = runtime
        .run("/chain", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(second.status, RunStatus::Completed);
    assert_eq!(second.run_id, 2);
    assert_eq!(runtime.session_stats().attempts, 6);
    assert_eq!(executor.calls().len(), 4);
    let ids = executor
        .calls()
        .into_iter()
        .map(|call| call.id)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(ids.len(), 4);
    runtime
        .switch_provider(
            model("local"),
            Arc::new(MockProvider::new()),
            SwitchPolicy::Reset,
        )
        .unwrap();
    assert!(runtime.history().is_empty());
    assert_eq!(runtime.session_stats().attempts, 6);
    assert_eq!(runtime.session_stats().reported_total_tokens, 180);
    assert_eq!(
        runtime
            .run("/chain", &CancellationToken::new(), &mut |_| {})
            .await
            .status,
        RunStatus::Completed
    );
    assert_eq!(runtime.session_stats().attempts, 9);
    let ids = executor
        .calls()
        .into_iter()
        .map(|call| call.id)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(
        ids.len(),
        6,
        "recreating a provider on the same connection must not repeat mock IDs"
    );
}

#[tokio::test]
async fn inconsistent_turns_and_duplicate_batches_are_rejected_before_execution() {
    for (response, parallel, reason) in [
        (
            turn(StopReason::FinalAnswer, vec![add_call("bad")], "done"),
            false,
            "inconsistent_model_turn",
        ),
        (
            turn(StopReason::ToolCalls, vec![], ""),
            false,
            "inconsistent_model_turn",
        ),
        (
            turn(
                StopReason::ToolCalls,
                vec![add_call("a"), add_call("b")],
                "",
            ),
            false,
            "parallel_calls_not_enabled",
        ),
        (
            turn(
                StopReason::ToolCalls,
                vec![add_call("same"), add_call("same")],
                "",
            ),
            true,
            "duplicate_or_invalid_tool_call_id",
        ),
    ] {
        let provider = Arc::new(ScriptedProvider::new(vec![response], false));
        let executor = Arc::new(RecordingExecutor::builtins());
        let mut runtime = build_runtime(
            provider,
            executor.clone(),
            RuntimeConfig {
                parallel_tool_calls: parallel,
                ..config()
            },
        );
        let report = runtime
            .run("test", &CancellationToken::new(), &mut |_| {})
            .await;
        assert_eq!(report.reason, reason);
        assert_ne!(report.status, RunStatus::Completed);
        assert!(executor.calls().is_empty());
    }
}

#[tokio::test]
async fn rejected_switch_preserves_original_model_and_exact_history() {
    let original = Arc::new(ScriptedProvider::new(
        vec![
            turn(StopReason::FinalAnswer, vec![], "first answer"),
            turn(
                StopReason::FinalAnswer,
                vec![],
                "still using original provider",
            ),
        ],
        true,
    ));
    let mut runtime = build_runtime(
        original.clone(),
        Arc::new(RecordingExecutor::builtins()),
        config(),
    );
    assert_eq!(
        runtime
            .run("first", &CancellationToken::new(), &mut |_| {})
            .await
            .status,
        RunStatus::Completed
    );
    let original_model = runtime.model().clone();
    let original_history = runtime.history().to_vec();
    let target = Arc::new(ScriptedProvider::new(vec![], false).with_capabilities(
        ProviderCapabilities {
            tools: false,
            ..Default::default()
        },
    ));
    let target_model = ModelRef {
        provider: ProviderKind::Gemini,
        connection: "unsupported-connection".into(),
        model: "unsupported-model".into(),
    };
    let error = runtime
        .switch_provider(target_model, target.clone(), SwitchPolicy::Reset)
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unsupported);
    assert_eq!(runtime.model(), &original_model);
    assert_eq!(runtime.history(), original_history.as_slice());
    assert_eq!(runtime.session_stats().attempts, 1);
    assert!(target.requests.lock().unwrap().is_empty());
    let report = runtime
        .run("second", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Completed);
    assert_eq!(
        report.final_answer.as_deref(),
        Some("still using original provider")
    );
    assert_eq!(original.requests.lock().unwrap().len(), 2);
    assert!(target.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn model_output_cap_is_sent_and_excess_explicit_limit_fails_before_request() {
    for (runtime_limit, token_budget, expected_limit) in [
        (None, None, Some(64)),
        (Some(32), None, Some(32)),
        (None, Some(40), Some(40)),
        (Some(65), None, None),
    ] {
        let provider = Arc::new(
            ScriptedProvider::new(vec![turn(StopReason::FinalAnswer, vec![], "answer")], false)
                .with_capabilities(ProviderCapabilities {
                    max_output_tokens: Some(64),
                    ..Default::default()
                }),
        );
        let mut runtime = build_runtime(
            provider.clone(),
            Arc::new(RecordingExecutor::builtins()),
            RuntimeConfig {
                max_output_tokens: runtime_limit,
                max_reported_tokens: token_budget,
                ..config()
            },
        );
        let report = runtime
            .run("test", &CancellationToken::new(), &mut |_| {})
            .await;
        let requests = provider.requests.lock().unwrap();
        if let Some(expected) = expected_limit {
            assert_eq!(report.status, RunStatus::Completed);
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0].options.max_output_tokens, Some(expected));
        } else {
            assert_eq!(report.status, RunStatus::Failed);
            assert_eq!(report.stats.attempts, 0);
            assert!(
                requests.is_empty(),
                "unsupported explicit limit must fail before generate"
            );
        }
    }
}
