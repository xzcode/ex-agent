//! End-to-end durable runtime acceptance tests. Providers are deterministic fixtures;
//! the child is killed only after SQLite acknowledges the selected durable boundary.
use agent_core::*;
use agent_protocol::*;
use agent_store_sqlite::SqliteStore;
use agent_tools::{PureTool, ToolRegistry};
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

static NEXT: AtomicU64 = AtomicU64::new(1);
const SESSION: &str = "durable-runtime-fixture";
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "ex-agent-runtime-recovery-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
    fn database(&self) -> PathBuf {
        self.0.join("sessions.sqlite")
    }
    fn marker(&self) -> PathBuf {
        self.0.join("tool-executions.txt")
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct FixtureProvider {
    requests: AtomicUsize,
    first_request_tools: Mutex<Option<Vec<String>>>,
    first_request_at_ms: AtomicU64,
}
impl ModelProvider for FixtureProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    fn generate<'a>(
        &'a self,
        request: &'a ModelRequest,
        cancellation: &'a CancellationToken,
        events: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            if self.requests.fetch_add(1, Ordering::SeqCst) == 0 {
                *self.first_request_tools.lock().unwrap() =
                    Some(request.tools.iter().map(|tool| tool.name.clone()).collect());
                self.first_request_at_ms.store(now_ms(), Ordering::SeqCst);
            }
            if cancellation.is_cancelled() {
                return Err(ModelError::cancelled());
            }
            self.capabilities().validate(request)?;
            let user = request
                .history
                .iter()
                .rposition(|item| matches!(item, ConversationItem::User { .. }))
                .unwrap();
            let results: Vec<_> = request.history[user..]
                .iter()
                .filter_map(|item| match item {
                    ConversationItem::ToolResult { result } => Some(result),
                    _ => None,
                })
                .collect();
            let calls = match results.len() {
                0 => vec![ToolCall {
                    id: format!("add-at-{user}"),
                    name: "add".into(),
                    arguments: json!({"a":100,"b":200}).to_string(),
                }],
                1 => vec![ToolCall {
                    id: format!("multiply-at-{user}"),
                    name: "multiply".into(),
                    arguments: json!({"a":results[0].output["value"],"b":2}).to_string(),
                }],
                _ => vec![],
            };
            let turn = ModelTurn {
                text: if calls.is_empty() {
                    "600".into()
                } else {
                    String::new()
                },
                stop_reason: if calls.is_empty() {
                    StopReason::FinalAnswer
                } else {
                    StopReason::ToolCalls
                },
                calls,
                usage: Usage {
                    input_tokens: Some(20),
                    output_tokens: Some(10),
                    total_tokens: Some(30),
                    source: UsageSource::Reported,
                    ..Usage::default()
                },
                replay: Some(ProviderReplay {
                    scope: request.replay_scope("durability-fixture-v1"),
                    payload: json!({"opaque_signed_response":"keep exactly", "stage":results.len()}),
                }),
            };
            events(ModelEvent::Started);
            for call in &turn.calls {
                events(ModelEvent::ToolCallReady { call: call.clone() });
            }
            if !turn.text.is_empty() {
                events(ModelEvent::TextDelta {
                    item_id: "answer".into(),
                    part_index: 0,
                    text: turn.text.clone(),
                });
            }
            events(ModelEvent::UsageUpdated {
                usage: turn.usage.clone(),
            });
            events(ModelEvent::Finished {
                reason: turn.stop_reason.clone(),
            });
            Ok(turn)
        })
    }
}

struct FailureProvider {
    retryable: bool,
    retry_after_ms: u64,
}
impl ModelProvider for FailureProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    fn generate<'a>(
        &'a self,
        _request: &'a ModelRequest,
        _cancellation: &'a CancellationToken,
        events: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            events(ModelEvent::Started);
            let mut error = ModelError::new(
                if self.retryable {
                    ErrorKind::Transport
                } else {
                    ErrorKind::InvalidRequest
                },
                "fixture model failure",
            );
            error.retryable = self.retryable;
            error.retry_after_ms = Some(self.retry_after_ms);
            Err(error)
        })
    }
}

struct NewlyRegisteredTool;
impl PureTool for NewlyRegisteredTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "newly_registered".into(),
            description: "Fixture tool registered between processes".into(),
            input_schema: json!({"type":"object","additionalProperties":false}),
        }
    }
    fn execute(&self, _arguments: &serde_json::Value) -> Result<serde_json::Value, String> {
        Ok(json!(null))
    }
}

struct CountingTools {
    registry: ToolRegistry,
    executions: AtomicUsize,
    marker: Option<PathBuf>,
}
impl CountingTools {
    fn new(marker: Option<PathBuf>) -> Self {
        Self {
            registry: ToolRegistry::with_builtins(),
            executions: AtomicUsize::new(0),
            marker,
        }
    }
}
impl ToolExecutor for CountingTools {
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
        self.registry.prepare(call, active)
    }
    fn execute<'a>(
        &'a self,
        call: &'a PreparedToolCall,
        context: &'a ToolExecutionContext,
        cancellation: &'a CancellationToken,
    ) -> ToolFuture<'a> {
        Box::pin(async move {
            self.executions.fetch_add(1, Ordering::SeqCst);
            if let Some(path) = &self.marker {
                // Test-only evidence of invocation, outside the agent's tool registry.
                let mut file = fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .unwrap();
                writeln!(file, "{}", call.call.id).unwrap();
                file.sync_all().unwrap();
            }
            ToolExecutor::execute(&self.registry, call, context, cancellation).await
        })
    }
}

fn runtime(
    provider: Arc<dyn ModelProvider>,
    tools: Arc<CountingTools>,
    config: RuntimeConfig,
    store: Arc<dyn SessionStore>,
) -> Runtime {
    let mut runtime = Runtime::new(
        ModelRef {
            provider: ProviderKind::Mock,
            connection: "fixture".into(),
            model: "durability-fixture".into(),
        },
        SESSION.into(),
        Some("persistent instruction".into()),
        provider,
        tools,
        config,
    )
    .unwrap();
    runtime.attach_store(store).unwrap();
    runtime
}
fn marker_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
        .try_into()
        .unwrap()
}

enum Boundary {
    Intent,
    Result,
    Request,
    Usage,
    Returned,
    Failed,
    RetryWaiting,
    FenceIntent,
}
struct BoundaryStore {
    inner: Arc<SqliteStore>,
    boundary: Boundary,
    fired: AtomicBool,
    successor: Mutex<Option<StoreLease>>,
}
impl BoundaryStore {
    fn new(inner: Arc<SqliteStore>, boundary: Boundary) -> Self {
        Self {
            inner,
            boundary,
            fired: AtomicBool::new(false),
            successor: Mutex::new(None),
        }
    }
    fn matches(&self, change: &StoreCommit<'_>) -> bool {
        match self.boundary {
            Boundary::Intent | Boundary::FenceIntent => change
                .journal
                .iter()
                .any(|entry| entry.state == JournalState::Intent),
            Boundary::Result => change
                .journal
                .iter()
                .any(|entry| entry.state == JournalState::Succeeded),
            Boundary::Request => change.snapshot.current_run.as_ref().is_some_and(|run| {
                run.phase == RunPhase::RequestingModel && run.stats.attempts == 1
            }),
            Boundary::Usage => change.events.iter().any(|event| {
                matches!(
                    event.event,
                    RuntimeEventKind::Model {
                        event: ModelEvent::UsageUpdated { .. }
                    }
                )
            }),
            Boundary::Returned => change.events.iter().any(|event| matches!(&event.event, RuntimeEventKind::ModelTurnReceived { turn } if turn.stop_reason == StopReason::FinalAnswer)),
            Boundary::Failed => change.events.iter().any(|event| matches!(&event.event, RuntimeEventKind::ModelFailed { .. })),
            Boundary::RetryWaiting => change.events.iter().any(|event| matches!(&event.event, RuntimeEventKind::RetryWaiting { .. })),
        }
    }
}
impl SessionStore for BoundaryStore {
    fn load(&self, session_id: &str) -> Result<Option<StoredSession>, StoreError> {
        self.inner.load(session_id)
    }
    fn list(&self) -> Result<Vec<SessionSummary>, StoreError> {
        self.inner.list()
    }
    fn acquire(
        &self,
        session_id: &str,
        owner: &str,
        ttl_ms: u64,
    ) -> Result<StoreLease, StoreError> {
        self.inner.acquire(session_id, owner, ttl_ms)
    }
    fn renew(&self, lease: &StoreLease, ttl_ms: u64) -> Result<StoreLease, StoreError> {
        self.inner.renew(lease, ttl_ms)
    }
    fn release(&self, lease: &StoreLease) -> Result<(), StoreError> {
        self.inner.release(lease)
    }
    fn events(
        &self,
        session_id: &str,
        after_sequence: u64,
        limit: usize,
    ) -> Result<Vec<RuntimeEvent>, StoreError> {
        self.inner.events(session_id, after_sequence, limit)
    }
    fn journal(&self, session_id: &str) -> Result<Vec<ToolJournalEntry>, StoreError> {
        self.inner.journal(session_id)
    }
    fn commit(&self, change: StoreCommit<'_>) -> Result<u64, StoreError> {
        let matched = self.matches(&change);
        let lease = change.lease.clone();
        let revision = self.inner.commit(change)?;
        if matched && !self.fired.swap(true, Ordering::SeqCst) {
            if matches!(self.boundary, Boundary::FenceIntent) {
                self.inner.release(&lease)?;
                *self.successor.lock().unwrap() =
                    Some(self.inner.acquire(SESSION, "replacement-owner", 30_000)?);
            } else {
                // Use the normal lease until the durable checkpoint is acknowledged,
                // then shorten this same owner's real lease for kill-and-expiry recovery.
                // This current-thread worker parks before another heartbeat can renew it.
                let lease = self.inner.renew(&lease, 1_000)?;
                println!("DURABLE_BOUNDARY_COMMITTED {}", lease.expires_at_ms);
                std::io::stdout().flush().unwrap();
                loop {
                    std::thread::park();
                }
            }
        }
        Ok(revision)
    }
}

#[tokio::test]
async fn crash_runtime_worker() {
    let Some(path) = std::env::var_os("EX_AGENT_RUNTIME_CRASH_DB") else {
        return;
    };
    let boundary_name = std::env::var("EX_AGENT_RUNTIME_CRASH_BOUNDARY").unwrap();
    let boundary = match boundary_name.as_str() {
        "intent" => Boundary::Intent,
        "result" => Boundary::Result,
        "request" => Boundary::Request,
        "usage" => Boundary::Usage,
        "returned" => Boundary::Returned,
        "failed_nonretryable" | "failed_no_retry_budget" | "failed_retryable" => Boundary::Failed,
        "retry_waiting" => Boundary::RetryWaiting,
        _ => panic!("invalid crash boundary"),
    };
    let path = PathBuf::from(path);
    let marker = path.parent().unwrap().join("tool-executions.txt");
    let store = Arc::new(BoundaryStore::new(
        Arc::new(SqliteStore::open(path).unwrap()),
        boundary,
    ));
    let config = RuntimeConfig {
        max_retries: if boundary_name == "failed_no_retry_budget" {
            0
        } else {
            2
        },
        retry_base_ms: 5,
        ..RuntimeConfig::default()
    };
    let provider: Arc<dyn ModelProvider> =
        if boundary_name.starts_with("failed_") || boundary_name == "retry_waiting" {
            Arc::new(FailureProvider {
                retryable: boundary_name != "failed_nonretryable",
                retry_after_ms: if boundary_name == "retry_waiting" {
                    // Leave a real cooldown after the checkpoint lease expires.
                    10_000
                } else {
                    5
                },
            })
        } else {
            Arc::new(FixtureProvider::default())
        };
    let mut runtime = runtime(
        provider,
        Arc::new(CountingTools::new(Some(marker))),
        config,
        store,
    );
    let report = runtime
        .run("calculate", &CancellationToken::new(), &mut |_| {})
        .await;
    panic!(
        "runtime returned before crash checkpoint: {:?} {}",
        report.status, report.reason
    );
}

fn crash_at(directory: &Directory, boundary: &str) -> Arc<SqliteStore> {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_runtime_worker", "--nocapture"])
        .env("EX_AGENT_RUNTIME_CRASH_DB", directory.database())
        .env("EX_AGENT_RUNTIME_CRASH_BOUNDARY", boundary)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let expires = loop {
        let mut line = String::new();
        assert!(
            reader.read_line(&mut line).unwrap() > 0,
            "worker exited before {boundary} checkpoint"
        );
        if let Some((_, expiry)) = line.split_once("DURABLE_BOUNDARY_COMMITTED ") {
            break expiry.trim().parse::<u64>().unwrap();
        }
    };
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    std::thread::sleep(Duration::from_millis(expires.saturating_sub(now_ms()) + 10));
    Arc::new(SqliteStore::open(directory.database()).unwrap())
}

#[tokio::test]
async fn completed_runtime_reopens_exact_history_stats_ids_and_archive_then_continues() {
    let directory = Directory::new();
    let store = Arc::new(SqliteStore::open(directory.database()).unwrap());
    let provider = Arc::new(FixtureProvider::default());
    let tools = Arc::new(CountingTools::new(None));
    let mut first = runtime(
        provider.clone(),
        tools.clone(),
        RuntimeConfig::default(),
        store.clone(),
    );
    let mut delivered = Vec::new();
    let report = first
        .run("calculate", &CancellationToken::new(), &mut |event| {
            // Persist-before-publish is checked at the actual callback, not after run completion.
            let persisted = store.events(SESSION, event.sequence - 1, 1).unwrap();
            assert_eq!(persisted[0].sequence, event.sequence);
            delivered.push(event);
        })
        .await;
    assert_eq!(report.status, RunStatus::Completed, "{}", report.reason);
    assert_eq!(report.final_answer.as_deref(), Some("600"));
    assert_eq!(report.stats.attempts, 3);
    assert_eq!(report.stats.tool_successes, 2);
    assert_eq!(report.stats.reported_total_tokens, 90);
    assert_eq!(tools.executions.load(Ordering::SeqCst), 2);
    let saved = store.load(SESSION).unwrap().unwrap();
    assert!(!saved.snapshot.seen_calls.is_empty());
    assert_eq!(saved.snapshot.history, first.history());
    let first_sequence = saved.snapshot.event_sequence;
    assert!(first_sequence > 0);
    for (index, event) in delivered.iter().enumerate() {
        assert_eq!(event.sequence, index as u64 + 1);
    }
    assert_eq!(
        store.events(SESSION, 0, 10_000).unwrap().len(),
        delivered.len()
    );
    drop(first);
    drop(store);

    let reopened = Arc::new(SqliteStore::open(directory.database()).unwrap());
    let mut second = runtime(
        Arc::new(FixtureProvider::default()),
        Arc::new(CountingTools::new(None)),
        RuntimeConfig::default(),
        reopened.clone(),
    );
    assert_eq!(second.history(), saved.snapshot.history);
    assert_eq!(
        serde_json::to_value(second.session_stats()).unwrap(),
        serde_json::to_value(&saved.snapshot.session_stats).unwrap()
    );
    assert_eq!(second.last_report().unwrap().run_id, 1);
    let second_report = second
        .run("calculate again", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(
        second_report.status,
        RunStatus::Completed,
        "{}",
        second_report.reason
    );
    assert_eq!((second_report.run_id, second_report.turn_id), (2, 2));
    assert_eq!(second.session_stats().attempts, 6);
    let more = reopened.events(SESSION, first_sequence, 10_000).unwrap();
    assert_eq!(more[0].sequence, first_sequence + 1);
    assert!(more
        .iter()
        .all(|event| event.run_id == 2 && event.turn_id == 2));
}

#[tokio::test]
async fn committed_intent_survives_kill_and_unknown_blocks_even_an_exhausted_tool_budget() {
    let directory = Directory::new();
    let store = crash_at(&directory, "intent");
    assert!(marker_lines(&directory.marker()).is_empty());
    assert_eq!(
        store.journal(SESSION).unwrap()[0].state,
        JournalState::Intent
    );
    let tools = Arc::new(CountingTools::new(Some(directory.marker())));
    let provider = Arc::new(FixtureProvider::default());
    let config = RuntimeConfig {
        max_tool_calls: Some(1),
        ..RuntimeConfig::default()
    };
    let mut resumed = runtime(
        provider.clone(),
        tools.clone(),
        config.clone(),
        store.clone(),
    );
    assert!(resumed.has_pending_run());
    let report = resumed.resume(&CancellationToken::new(), &mut |_| {}).await;
    assert_eq!(report.reason, "tool_result_unknown");
    assert!(resumed.has_pending_run());
    assert_eq!(
        store.journal(SESSION).unwrap()[0].state,
        JournalState::Unknown
    );
    assert_eq!(provider.requests.load(Ordering::SeqCst), 0);
    assert_eq!(tools.executions.load(Ordering::SeqCst), 0);
    drop(resumed);
    let mut again = runtime(provider, tools.clone(), config, store);
    assert_eq!(
        again
            .resume(&CancellationToken::new(), &mut |_| {})
            .await
            .reason,
        "tool_result_unknown"
    );
    assert!(again.has_pending_run());
    assert_eq!(tools.executions.load(Ordering::SeqCst), 0);
    assert!(marker_lines(&directory.marker()).is_empty());
}

#[tokio::test]
async fn committed_tool_result_survives_kill_and_resume_never_repeats_the_tool() {
    let directory = Directory::new();
    let store = crash_at(&directory, "result");
    assert_eq!(marker_lines(&directory.marker()), ["add-at-0"]);
    assert_eq!(
        store.journal(SESSION).unwrap()[0].state,
        JournalState::Succeeded
    );
    let tools = Arc::new(CountingTools::new(Some(directory.marker())));
    let mut resumed = runtime(
        Arc::new(FixtureProvider::default()),
        tools.clone(),
        RuntimeConfig::default(),
        store.clone(),
    );
    let report = resumed.resume(&CancellationToken::new(), &mut |_| {}).await;
    assert_eq!(report.status, RunStatus::Completed, "{}", report.reason);
    assert_eq!(report.final_answer.as_deref(), Some("600"));
    assert_eq!(report.stats.tool_attempts, 2);
    assert_eq!(report.stats.tool_successes, 2);
    assert_eq!(tools.executions.load(Ordering::SeqCst), 1);
    assert_eq!(
        marker_lines(&directory.marker()),
        ["add-at-0", "multiply-at-0"]
    );
    assert_eq!(store.journal(SESSION).unwrap().len(), 2);
    assert_eq!(
        resumed
            .history()
            .iter()
            .filter(|item| matches!(item, ConversationItem::ToolResult { .. }))
            .count(),
        2
    );
}

#[tokio::test]
async fn complete_response_survives_kill_and_resume_consumes_it_without_another_request() {
    let directory = Directory::new();
    let store = crash_at(&directory, "returned");
    let checkpoint = store
        .load(SESSION)
        .unwrap()
        .unwrap()
        .snapshot
        .current_run
        .unwrap();
    assert_eq!(checkpoint.phase, RunPhase::ModelReturned);
    assert_eq!(checkpoint.returned_turn.as_ref().unwrap().text, "600");
    assert_eq!(checkpoint.stats.responses, 3);
    let provider = Arc::new(FixtureProvider::default());
    let tools = Arc::new(CountingTools::new(Some(directory.marker())));
    let mut resumed = runtime(
        provider.clone(),
        tools.clone(),
        RuntimeConfig::default(),
        store.clone(),
    );
    let report = resumed.resume(&CancellationToken::new(), &mut |_| {}).await;
    assert_eq!(report.status, RunStatus::Completed, "{}", report.reason);
    assert_eq!(report.final_answer.as_deref(), Some("600"));
    assert_eq!(report.stats.attempts, 3);
    assert_eq!(report.stats.reported_total_tokens, 90);
    assert_eq!(provider.requests.load(Ordering::SeqCst), 0);
    assert_eq!(tools.executions.load(Ordering::SeqCst), 0);
    assert_eq!(
        marker_lines(&directory.marker()),
        ["add-at-0", "multiply-at-0"]
    );
    assert!(store
        .load(SESSION)
        .unwrap()
        .unwrap()
        .snapshot
        .current_run
        .is_none());
}

#[tokio::test]
async fn interrupted_model_attempt_is_counted_and_gets_a_new_attempt_id_on_resume() {
    let directory = Directory::new();
    let store = crash_at(&directory, "request");
    let before = store.load(SESSION).unwrap().unwrap().snapshot;
    let checkpoint = before.current_run.unwrap();
    assert_eq!(checkpoint.phase, RunPhase::RequestingModel);
    assert_eq!(checkpoint.stats.attempts, 1);
    let provider = Arc::new(FixtureProvider::default());
    let mut resumed = runtime(
        provider.clone(),
        Arc::new(CountingTools::new(None)),
        RuntimeConfig::default(),
        store.clone(),
    );
    let report = resumed.resume(&CancellationToken::new(), &mut |_| {}).await;
    assert_eq!(report.status, RunStatus::Completed, "{}", report.reason);
    assert_eq!(report.stats.attempts, 4);
    assert_eq!(report.stats.responses, 3);
    assert_eq!(report.stats.unreported_attempts, 1);
    assert_eq!(report.stats.retries, 1);
    assert_eq!(provider.requests.load(Ordering::SeqCst), 3);
    let requests: Vec<_> = store
        .events(SESSION, 0, 10_000)
        .unwrap()
        .into_iter()
        .filter(|event| matches!(event.event, RuntimeEventKind::ModelRequested))
        .collect();
    assert_eq!(
        requests
            .iter()
            .map(|event| event.attempt)
            .collect::<Vec<_>>(),
        [2, 3, 4]
    );
    assert_eq!(requests[0].step, checkpoint.ids.step_id);
}

async fn assert_failed_checkpoint_is_not_retried(boundary: &str, max_retries: u64) {
    let directory = Directory::new();
    let store = crash_at(&directory, boundary);
    let checkpoint = store
        .load(SESSION)
        .unwrap()
        .unwrap()
        .snapshot
        .current_run
        .unwrap();
    assert_eq!(checkpoint.phase, RunPhase::ModelFailed);
    assert_eq!(
        checkpoint.returned_error.as_ref().unwrap().message,
        "fixture model failure"
    );
    assert_eq!(checkpoint.stats.attempts, 1);
    assert_eq!(checkpoint.stats.unreported_attempts, 1);
    let provider = Arc::new(FixtureProvider::default());
    let tools = Arc::new(CountingTools::new(None));
    let config = RuntimeConfig {
        max_retries,
        ..RuntimeConfig::default()
    };
    let mut resumed = runtime(provider.clone(), tools.clone(), config, store.clone());
    let report = resumed.resume(&CancellationToken::new(), &mut |_| {}).await;
    assert_eq!(report.status, RunStatus::Failed, "{}", report.reason);
    assert!(!resumed.has_pending_run());
    assert_eq!(report.stats.attempts, 1);
    assert_eq!(report.stats.retries, 0);
    assert_eq!(report.stats.unreported_attempts, 1);
    assert_eq!(provider.requests.load(Ordering::SeqCst), 0);
    assert_eq!(tools.executions.load(Ordering::SeqCst), 0);
    assert_eq!(
        store
            .events(SESSION, 0, 10_000)
            .unwrap()
            .iter()
            .filter(|event| matches!(&event.event, RuntimeEventKind::ModelFailed { .. }))
            .count(),
        1
    );
}

#[tokio::test]
async fn nonretryable_model_failure_survives_kill_without_another_request() {
    assert_failed_checkpoint_is_not_retried("failed_nonretryable", 2).await;
}

#[tokio::test]
async fn model_failure_with_zero_retry_budget_survives_kill_without_another_request() {
    assert_failed_checkpoint_is_not_retried("failed_no_retry_budget", 0).await;
}

#[tokio::test]
async fn retryable_model_failure_preserves_step_active_tools_and_usage_counts_after_kill() {
    let directory = Directory::new();
    let store = crash_at(&directory, "failed_retryable");
    let checkpoint = store
        .load(SESSION)
        .unwrap()
        .unwrap()
        .snapshot
        .current_run
        .unwrap();
    assert_eq!(checkpoint.phase, RunPhase::ModelFailed);
    assert!(checkpoint.returned_error.as_ref().unwrap().retryable);
    let expected_tools: Vec<_> = checkpoint
        .active_tools
        .tools
        .iter()
        .map(|tool| tool.definition.name.clone())
        .collect();
    let provider = Arc::new(FixtureProvider::default());
    let tools = Arc::new(CountingTools::new(None));
    tools
        .registry
        .register(Box::new(NewlyRegisteredTool))
        .unwrap();
    assert!(tools.registry.snapshot(None).unwrap().revision > checkpoint.active_tools.revision);
    let config = RuntimeConfig {
        retry_base_ms: 5,
        ..RuntimeConfig::default()
    };
    let mut resumed = runtime(provider.clone(), tools, config, store.clone());
    let report = resumed.resume(&CancellationToken::new(), &mut |_| {}).await;
    assert_eq!(report.status, RunStatus::Completed, "{}", report.reason);
    assert_eq!(report.stats.attempts, 4);
    assert_eq!(report.stats.responses, 3);
    assert_eq!(report.stats.retries, 1);
    assert_eq!(report.stats.unreported_attempts, 1);
    assert_eq!(report.stats.reported_total_tokens, 90);
    assert_eq!(
        *provider.first_request_tools.lock().unwrap(),
        Some(expected_tools)
    );
    let requests: Vec<_> = store
        .events(SESSION, 0, 10_000)
        .unwrap()
        .into_iter()
        .filter(|event| matches!(event.event, RuntimeEventKind::ModelRequested))
        .collect();
    assert_eq!(
        requests
            .iter()
            .map(|event| event.attempt)
            .collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    assert_eq!(requests[1].step, checkpoint.ids.step_id);
    assert_eq!(requests[1].attempt, checkpoint.ids.attempt_id + 1);
}

#[tokio::test]
async fn committed_retry_decision_keeps_its_deadline_and_does_not_consume_budget_twice() {
    let directory = Directory::new();
    let store = crash_at(&directory, "retry_waiting");
    let checkpoint = store
        .load(SESSION)
        .unwrap()
        .unwrap()
        .snapshot
        .current_run
        .unwrap();
    assert_eq!(checkpoint.phase, RunPhase::Ready);
    assert_eq!(checkpoint.retries, 1);
    assert!(checkpoint.returned_error.is_none());
    let deadline = checkpoint
        .retry_not_before_ms
        .expect("retry decision must persist its deadline");
    let provider = Arc::new(FixtureProvider::default());
    let config = RuntimeConfig {
        max_retries: 1,
        retry_base_ms: 5,
        ..RuntimeConfig::default()
    };
    let mut resumed = runtime(
        provider.clone(),
        Arc::new(CountingTools::new(None)),
        config,
        store.clone(),
    );
    assert!(
        now_ms() < deadline,
        "fixture must resume before the persisted retry cooldown ends"
    );
    let report = resumed.resume(&CancellationToken::new(), &mut |_| {}).await;
    assert_eq!(report.status, RunStatus::Completed, "{}", report.reason);
    assert_eq!(report.stats.attempts, 4);
    assert_eq!(report.stats.retries, 1);
    assert_eq!(report.stats.unreported_attempts, 1);
    assert_eq!(provider.requests.load(Ordering::SeqCst), 3);
    assert!(provider.first_request_at_ms.load(Ordering::SeqCst) >= deadline);
    let requests: Vec<_> = store
        .events(SESSION, 0, 10_000)
        .unwrap()
        .into_iter()
        .filter(|event| matches!(event.event, RuntimeEventKind::ModelRequested))
        .collect();
    assert_eq!(requests[1].step, checkpoint.ids.step_id);
    assert_eq!(requests[1].attempt, checkpoint.ids.attempt_id + 1);
}

#[tokio::test]
async fn incomplete_usage_cannot_turn_into_a_zero_cost_retry_under_a_token_budget() {
    for boundary in ["request", "usage"] {
        let directory = Directory::new();
        let store = crash_at(&directory, boundary);
        let provider = Arc::new(FixtureProvider::default());
        let tools = Arc::new(CountingTools::new(None));
        let config = RuntimeConfig {
            max_reported_tokens: Some(1_000),
            ..RuntimeConfig::default()
        };
        let mut resumed = runtime(provider.clone(), tools.clone(), config, store);
        let report = resumed.resume(&CancellationToken::new(), &mut |_| {}).await;
        assert_eq!(report.status, RunStatus::Stopped, "{}", report.reason);
        assert_eq!(report.reason, "usage_unknown_under_token_budget");
        assert_eq!(report.stats.attempts, 1);
        if boundary == "request" {
            assert_eq!(report.stats.unreported_attempts, 1);
        } else {
            assert_eq!(report.stats.reported_total_tokens, 30);
            assert_eq!(report.stats.incomplete_usage_attempts, 1);
        }
        assert_eq!(provider.requests.load(Ordering::SeqCst), 0);
        assert_eq!(tools.executions.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn stale_revision_is_rejected_before_any_provider_or_tool_execution() {
    let directory = Directory::new();
    let store = Arc::new(SqliteStore::open(directory.database()).unwrap());
    let stale_provider = Arc::new(FixtureProvider::default());
    let stale_tools = Arc::new(CountingTools::new(None));
    let mut stale = runtime(
        stale_provider.clone(),
        stale_tools.clone(),
        RuntimeConfig::default(),
        store.clone(),
    );
    let mut winner = runtime(
        Arc::new(FixtureProvider::default()),
        Arc::new(CountingTools::new(None)),
        RuntimeConfig::default(),
        store.clone(),
    );
    assert_eq!(
        winner
            .run("calculate", &CancellationToken::new(), &mut |_| {})
            .await
            .status,
        RunStatus::Completed
    );
    let before = store.load(SESSION).unwrap().unwrap();
    let report = stale
        .run("stale request", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Failed);
    assert!(report.reason.contains("Conflict"));
    assert_eq!(stale_provider.requests.load(Ordering::SeqCst), 0);
    assert_eq!(stale_tools.executions.load(Ordering::SeqCst), 0);
    let after = store.load(SESSION).unwrap().unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(
        after.snapshot.event_sequence,
        before.snapshot.event_sequence
    );
}

#[tokio::test]
async fn failed_run_keeps_full_input_response_and_replay_archive_after_history_rollback_and_reset()
{
    let directory = Directory::new();
    let store = Arc::new(SqliteStore::open(directory.database()).unwrap());
    let tools = Arc::new(CountingTools::new(None));
    let config = RuntimeConfig {
        max_attempts: 1,
        ..RuntimeConfig::default()
    };
    let mut runtime = runtime(
        Arc::new(FixtureProvider::default()),
        tools.clone(),
        config,
        store.clone(),
    );
    let prompt = "archive this complete private user input";
    let report = runtime
        .run(prompt, &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Stopped, "{}", report.reason);
    assert_eq!(report.reason, "max_attempts");
    assert!(runtime.history().is_empty());
    assert_eq!(tools.executions.load(Ordering::SeqCst), 0);
    let archived = store.events(SESSION, 0, 10_000).unwrap();
    assert!(archived.iter().any(
        |event| matches!(&event.event, RuntimeEventKind::UserMessage { text } if text == prompt)
    ));
    let turn = archived
        .iter()
        .find_map(|event| match &event.event {
            RuntimeEventKind::ModelTurnReceived { turn } => Some(turn),
            _ => None,
        })
        .unwrap();
    assert_eq!(turn.calls[0].arguments, r#"{"a":100,"b":200}"#);
    assert_eq!(
        turn.replay.as_ref().unwrap().payload,
        json!({"opaque_signed_response":"keep exactly", "stage":0})
    );
    assert_eq!(turn.usage.total(), Some(30));
    runtime.reset_context().unwrap();
    assert_eq!(
        serde_json::to_value(store.events(SESSION, 0, 10_000).unwrap()).unwrap(),
        serde_json::to_value(archived).unwrap()
    );
    assert!(store
        .load(SESSION)
        .unwrap()
        .unwrap()
        .snapshot
        .history
        .is_empty());
}

#[tokio::test]
async fn superseded_lease_after_intent_fails_closed_before_tool_execution() {
    let directory = Directory::new();
    let inner = Arc::new(SqliteStore::open(directory.database()).unwrap());
    let store = Arc::new(BoundaryStore::new(inner.clone(), Boundary::FenceIntent));
    let tools = Arc::new(CountingTools::new(None));
    let mut runtime = runtime(
        Arc::new(FixtureProvider::default()),
        tools.clone(),
        RuntimeConfig::default(),
        store.clone(),
    );
    let report = runtime
        .run("calculate", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(report.status, RunStatus::Failed);
    assert!(report.reason.contains("LeaseLost"));
    assert_eq!(tools.executions.load(Ordering::SeqCst), 0);
    assert_eq!(
        inner.journal(SESSION).unwrap()[0].state,
        JournalState::Intent
    );
    let again = runtime.resume(&CancellationToken::new(), &mut |_| {}).await;
    assert_eq!(again.reason, "reopen_session_after_storage_failure");
    assert_eq!(tools.executions.load(Ordering::SeqCst), 0);
    inner
        .release(store.successor.lock().unwrap().as_ref().unwrap())
        .unwrap();
}
