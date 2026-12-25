use crate::{
    context::{prepare_context, ContextConfig, TokenEstimate},
    events::{EventHub, EventSubscription, RunLimiter},
    store::*,
    CancellationToken, ModelProvider, PermissionPolicy, ToolExecutor,
};
use agent_protocol::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuntimeConfig {
    pub max_attempts: u64,
    pub max_retries: u64,
    pub max_reported_tokens: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub parallel_tool_calls: bool,
    pub retry_base_ms: u64,
    pub model_timeout_ms: Option<u64>,
    pub tool_timeout_ms: Option<u64>,
    pub run_timeout_ms: Option<u64>,
    pub max_tool_calls: Option<u64>,
    pub lease_ttl_ms: u64,
    pub context: ContextConfig,
}
impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            max_attempts: 12,
            max_retries: 2,
            max_reported_tokens: None,
            max_output_tokens: None,
            parallel_tool_calls: false,
            retry_base_ms: 250,
            model_timeout_ms: Some(120_000),
            tool_timeout_ms: Some(30_000),
            run_timeout_ms: None,
            max_tool_calls: None,
            lease_ttl_ms: 30_000,
            context: ContextConfig::default(),
        }
    }
}
impl RuntimeConfig {
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.max_attempts == 0
            || self.lease_ttl_ms < 3
            || [
                self.max_reported_tokens,
                self.max_output_tokens,
                self.model_timeout_ms,
                self.tool_timeout_ms,
                self.run_timeout_ms,
                self.max_tool_calls,
            ]
            .contains(&Some(0))
        {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "runtime budgets must be positive; lease duration must be at least 3ms",
            ));
        }
        self.context.validate()
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RunStats {
    pub attempts: u64,
    pub responses: u64,
    pub retries: u64,
    pub tool_attempts: u64,
    pub tool_successes: u64,
    pub tool_failures: u64,
    pub reported_input_tokens: u64,
    pub reported_output_tokens: u64,
    pub reported_total_tokens: u64,
    pub unreported_attempts: u64,
    pub incomplete_usage_attempts: u64,
}
impl RunStats {
    fn record(&mut self, usage: Option<&Usage>) {
        if let Some(u) = usage.filter(|u| u.source == UsageSource::Reported) {
            self.reported_input_tokens = self
                .reported_input_tokens
                .saturating_add(u.input_tokens.unwrap_or(0));
            self.reported_output_tokens = self
                .reported_output_tokens
                .saturating_add(u.output_tokens.unwrap_or(0));
            if let Some(total) = u.total() {
                self.reported_total_tokens = self.reported_total_tokens.saturating_add(total);
            } else {
                self.unreported_attempts = self.unreported_attempts.saturating_add(1);
            }
        } else {
            self.unreported_attempts = self.unreported_attempts.saturating_add(1);
        }
    }
    fn interrupted(&mut self, usage: Option<&Usage>) {
        self.record(usage);
        if usage.is_some_and(|u| u.source == UsageSource::Reported && u.total().is_some()) {
            self.incomplete_usage_attempts += 1;
        }
    }
    fn merge(&mut self, other: &Self) {
        macro_rules! add { ($($f:ident),+) => { $(self.$f = self.$f.saturating_add(other.$f);)+ }; }
        add!(
            attempts,
            responses,
            retries,
            tool_attempts,
            tool_successes,
            tool_failures,
            reported_input_tokens,
            reported_output_tokens,
            reported_total_tokens,
            unreported_attempts,
            incomplete_usage_attempts
        );
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Completed,
    Stopped,
    Failed,
    Refused,
    Cancelled,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunReport {
    pub session_id: String,
    pub run_id: u64,
    pub turn_id: u64,
    pub status: RunStatus,
    pub reason: String,
    pub final_answer: Option<String>,
    pub stats: RunStats,
    pub elapsed_ms: u128,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeEvent {
    pub version: u32,
    pub session_id: String,
    pub run_id: u64,
    pub turn_id: u64,
    pub step: u64,
    pub attempt: u64,
    pub sequence: u64,
    pub event: RuntimeEventKind,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuntimeEventKind {
    RunStarted,
    UserMessage {
        text: String,
    },
    ModelTurnReceived {
        turn: Box<ModelTurn>,
    },
    RunResumed,
    ModelRequested,
    Model {
        event: ModelEvent,
    },
    ModelFailed {
        error: ModelError,
    },
    ContextPrepared {
        estimate: TokenEstimate,
        compacted_turns: usize,
        // Additive event-v2 metadata; old persisted events remain readable.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        planning_window_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reserved_output_tokens: Option<u64>,
    },
    RetryWaiting {
        delay_ms: u64,
    },
    AuthorizationChecked {
        call_id: String,
        authorization: AuthorizationRecord,
    },
    ToolStarted {
        call_id: String,
        name: String,
    },
    ToolFinished {
        result: ToolResult,
    },
    ToolUnknown {
        call_id: String,
    },
    RunFinished {
        status: RunStatus,
        reason: String,
    },
    RunPaused {
        status: RunStatus,
        reason: String,
    },
}

/// Persistence precedes delivery. A failed store cancels the in-flight provider and fails closed.
struct Emitter<'a> {
    snapshot: SessionSnapshot,
    revision: Option<u64>,
    store: Option<Arc<dyn SessionStore>>,
    lease: Option<StoreLease>,
    ids: ExecutionIds,
    failure: Option<ModelError>,
    hub: EventHub,
    cancellation: CancellationToken,
    sink: &'a mut (dyn FnMut(RuntimeEvent) + Send),
}
impl Emitter<'_> {
    fn checkpoint(
        &mut self,
        snapshot: SessionSnapshot,
        journal: &[ToolJournalEntry],
    ) -> Result<(), ModelError> {
        self.commit(snapshot, Vec::new(), journal)
    }
    fn emit(&mut self, event: RuntimeEventKind) -> Result<(), ModelError> {
        self.commit(self.snapshot.clone(), vec![event], &[])
    }
    /// A state transition and its observable events share one durable commit.
    fn commit(
        &mut self,
        mut snapshot: SessionSnapshot,
        kinds: Vec<RuntimeEventKind>,
        journal: &[ToolJournalEntry],
    ) -> Result<(), ModelError> {
        self.check()?;
        snapshot.event_sequence = self.snapshot.event_sequence;
        let mut events = Vec::with_capacity(kinds.len());
        for kind in kinds {
            snapshot.event_sequence = snapshot
                .event_sequence
                .checked_add(1)
                .ok_or_else(|| ModelError::new(ErrorKind::Protocol, "event sequence overflow"))?;
            if let RuntimeEventKind::Model {
                event: ModelEvent::UsageUpdated { usage },
            } = &kind
            {
                if let Some(run) = &mut snapshot.current_run {
                    run.last_usage = Some(usage.clone());
                }
            }
            events.push(RuntimeEvent {
                version: 2,
                session_id: self.ids.session_id.clone(),
                run_id: self.ids.run_id,
                turn_id: self.ids.turn_id,
                step: self.ids.step_id,
                attempt: self.ids.attempt_id,
                sequence: snapshot.event_sequence,
                event: kind,
            });
        }
        if let (Some(store), Some(lease)) = (&self.store, &self.lease) {
            match store.commit(StoreCommit {
                lease,
                expected_revision: self.revision,
                snapshot: &snapshot,
                events: &events,
                journal,
            }) {
                Ok(revision) => self.revision = Some(revision),
                Err(error) => {
                    let error = store_error(error);
                    self.failure = Some(error.clone());
                    self.cancellation.cancel();
                    return Err(error);
                }
            }
        }
        self.snapshot = snapshot;
        for event in events {
            self.hub.publish(event.clone());
            (self.sink)(event);
        }
        Ok(())
    }
    fn check(&self) -> Result<(), ModelError> {
        self.failure.clone().map_or(Ok(()), Err)
    }
}

struct PureOnlyPolicy;
impl PermissionPolicy for PureOnlyPolicy {
    fn authorize(
        &self,
        call: &PreparedToolCall,
        context: &ExecutionContext,
    ) -> AuthorizationRecord {
        let pure = call.descriptor.effect == ToolEffect::Pure && call.requirements.is_empty();
        AuthorizationRecord {
            status: if pure {
                AuthorizationStatus::Allowed
            } else {
                AuthorizationStatus::Denied
            },
            policy_id: "core-pure-only-v1".into(),
            action_fingerprint: call.fingerprint(context),
            environment_id: context.environment_id.clone(),
            approval_id: None,
            expires_at_ms: None,
            reason: if pure {
                "pure tool"
            } else {
                "restricted operations require an enforcing permission backend"
            }
            .into(),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum SwitchPolicy {
    Reset,
    VisibleConversation,
}

pub struct Runtime {
    model: ModelRef,
    session_id: String,
    instructions: Option<String>,
    provider: Arc<dyn ModelProvider>,
    executor: Arc<dyn ToolExecutor>,
    policy: Arc<dyn PermissionPolicy>,
    config: RuntimeConfig,
    environment_id: String,
    workspace: Option<String>,
    host_data: BTreeMap<String, String>,
    active_tool_names: Option<Vec<String>>,
    history: Vec<ConversationItem>,
    seen_calls: HashSet<(ProviderKind, String, String, String)>,
    run_id: u64,
    turn_id: u64,
    sequence: u64,
    session_stats: RunStats,
    current_run: Option<RunCheckpoint>,
    last_report: Option<RunReport>,
    store: Option<Arc<dyn SessionStore>>,
    revision: Option<u64>,
    hub: EventHub,
    limiter: Option<RunLimiter>,
    memory_journal: Vec<ToolJournalEntry>,
    storage_poisoned: bool,
}
impl Runtime {
    pub fn new(
        model: ModelRef,
        session_id: String,
        instructions: Option<String>,
        provider: Arc<dyn ModelProvider>,
        executor: Arc<dyn ToolExecutor>,
        config: RuntimeConfig,
    ) -> Result<Self, ModelError> {
        config.validate()?;
        if session_id.is_empty() || model.connection.is_empty() || model.model.is_empty() {
            return Err(invalid("session, connection and model must be nonempty"));
        }
        Ok(Self {
            model,
            session_id,
            instructions,
            provider,
            executor,
            policy: Arc::new(PureOnlyPolicy),
            config,
            environment_id: "local-pure".into(),
            workspace: None,
            host_data: BTreeMap::new(),
            active_tool_names: None,
            history: Vec::new(),
            seen_calls: HashSet::new(),
            run_id: 0,
            turn_id: 0,
            sequence: 0,
            session_stats: RunStats::default(),
            current_run: None,
            last_report: None,
            store: None,
            revision: None,
            hub: EventHub::new(256)?,
            limiter: None,
            memory_journal: Vec::new(),
            storage_poisoned: false,
        })
    }
    pub fn with_policy(
        mut self,
        policy: Arc<dyn PermissionPolicy>,
        environment_id: String,
        workspace: Option<String>,
    ) -> Result<Self, ModelError> {
        if environment_id.is_empty() || self.store.is_some() || self.current_run.is_some() {
            return Err(invalid(
                "set execution environment before attaching storage or starting a run",
            ));
        }
        self.policy = policy;
        self.environment_id = environment_id;
        self.workspace = workspace;
        Ok(self)
    }
    pub fn with_limiter(mut self, limiter: RunLimiter) -> Self {
        self.limiter = Some(limiter);
        self
    }
    /// Set host-owned data once, before storage or execution. A restored session
    /// supplies its original values so references cannot silently change on resume.
    pub fn with_host_data(mut self, data: BTreeMap<String, String>) -> Result<Self, ModelError> {
        if self.store.is_some() || self.run_id != 0 || !self.history.is_empty() {
            return Err(invalid(
                "set host data before attaching storage or starting a run",
            ));
        }
        if data.len() > 32
            || data
                .iter()
                .any(|(key, value)| key.is_empty() || key.len() > 128 || value.len() > 1_048_576)
        {
            return Err(invalid("host data exceeds its entry or byte limits"));
        }
        self.host_data = data;
        Ok(self)
    }
    pub fn host_data(&self) -> &BTreeMap<String, String> {
        &self.host_data
    }
    pub fn subscribe(&self) -> EventSubscription {
        self.hub.subscribe()
    }
    pub fn model(&self) -> &ModelRef {
        &self.model
    }
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
    pub fn history(&self) -> &[ConversationItem] {
        &self.history
    }
    pub fn session_stats(&self) -> &RunStats {
        &self.session_stats
    }
    pub fn has_pending_run(&self) -> bool {
        self.current_run.is_some()
    }
    pub fn last_report(&self) -> Option<&RunReport> {
        self.last_report.as_ref()
    }
    pub fn tool_journal(&self) -> &[ToolJournalEntry] {
        &self.memory_journal
    }
    /// Inspect a pending exact action; only trusted host interaction can grant its approval.
    pub fn pending_approval(&self) -> Result<Option<PendingToolAction>, ModelError> {
        if self.storage_poisoned {
            return Err(invalid("reopen_session_after_storage_failure"));
        }
        let Some(run) = &self.current_run else {
            return Ok(None);
        };
        if run.phase != RunPhase::ExecutingTools {
            return Ok(None);
        }
        let Some(call) = run.pending_calls.get(run.next_tool) else {
            return Ok(None);
        };
        let key = format!("{}:{}:{}", run.ids.run_id, run.ids.step_id, call.id);
        if self.memory_journal.iter().any(|entry| entry.key == key) {
            return Ok(None);
        }
        let prepared = self
            .executor
            .prepare(call, &run.active_tools)
            .map_err(|_| invalid("pending tool no longer matches its active snapshot"))?;
        let execution = ExecutionContext {
            ids: run.ids.clone(),
            environment_id: self.environment_id.clone(),
            workspace: self.workspace.clone(),
        };
        let authorization = self.policy.authorize(&prepared, &execution);
        Ok(
            (authorization.status == AuthorizationStatus::ApprovalRequired).then_some(
                PendingToolAction {
                    prepared,
                    execution,
                    authorization,
                },
            ),
        )
    }
    pub fn active_tools(&self) -> Result<ActiveToolSet, ModelError> {
        self.executor.snapshot(self.active_tool_names.as_deref())
    }
    pub fn discover_tools(&self, query: &str) -> Vec<ToolDescriptor> {
        self.executor.discover(query)
    }
    pub fn activate_tools(&mut self, names: Vec<String>) -> Result<(), ModelError> {
        self.ensure_idle()?;
        self.executor.snapshot(Some(&names))?;
        let before = self.active_tool_names.replace(names);
        if let Err(error) = self.persist_idle() {
            self.active_tool_names = before;
            return Err(error);
        }
        Ok(())
    }
    pub fn attach_store(&mut self, store: Arc<dyn SessionStore>) -> Result<(), ModelError> {
        if self.store.is_some() || self.run_id != 0 || !self.history.is_empty() {
            return Err(invalid("attach a store to a new runtime only"));
        }
        if let Some(saved) = store.load(&self.session_id).map_err(store_error)? {
            let s = saved.snapshot;
            if s.schema_version != 1
                || s.session_id != self.session_id
                || s.model != self.model
                || s.environment_id != self.environment_id
                || s.workspace != self.workspace
            {
                return Err(invalid(
                    "saved session model or execution environment does not match",
                ));
            }
            self.executor.snapshot(s.active_tool_names.as_deref())?;
            self.instructions = s.instructions;
            self.host_data = s.host_data;
            self.history = s.history;
            self.active_tool_names = s.active_tool_names;
            self.seen_calls = s
                .seen_calls
                .into_iter()
                .map(|c| (c.provider, c.connection, c.model, c.call_id))
                .collect();
            self.run_id = s.run_counter;
            self.turn_id = s.turn_counter;
            self.sequence = s.event_sequence;
            self.session_stats = s.session_stats;
            self.current_run = s.current_run;
            self.last_report = s.last_report;
            self.revision = Some(saved.revision);
        }
        self.memory_journal = store.journal(&self.session_id).map_err(store_error)?;
        self.store = Some(store);
        Ok(())
    }
    pub fn reset_context(&mut self) -> Result<(), ModelError> {
        self.ensure_idle()?;
        let before = std::mem::take(&mut self.history);
        if let Err(error) = self.persist_idle() {
            self.history = before;
            return Err(error);
        }
        Ok(())
    }
    fn ensure_idle(&self) -> Result<(), ModelError> {
        if self.storage_poisoned {
            return Err(invalid("reopen_session_after_storage_failure"));
        }
        if self.current_run.is_some() {
            Err(invalid(
                "pending run must be resumed or explicitly abandoned first",
            ))
        } else {
            Ok(())
        }
    }
    pub fn switch_provider(
        &mut self,
        model: ModelRef,
        provider: Arc<dyn ModelProvider>,
        policy: SwitchPolicy,
    ) -> Result<(), ModelError> {
        self.ensure_idle()?;
        if model.connection.is_empty() || model.model.is_empty() {
            return Err(invalid("connection and model must be nonempty"));
        }
        let history = match policy {
            SwitchPolicy::Reset => Vec::new(),
            SwitchPolicy::VisibleConversation => self
                .history
                .iter()
                .filter_map(|item| match item {
                    ConversationItem::User { .. } => Some(item.clone()),
                    ConversationItem::Assistant { turn }
                        if turn.stop_reason == StopReason::FinalAnswer && !turn.text.is_empty() =>
                    {
                        Some(ConversationItem::Assistant {
                            turn: Box::new(ModelTurn {
                                text: turn.text.clone(),
                                calls: Vec::new(),
                                stop_reason: StopReason::FinalAnswer,
                                usage: Usage::default(),
                                replay: None,
                            }),
                        })
                    }
                    _ => None,
                })
                .collect(),
        };
        let probe = ModelRequest {
            model: model.clone(),
            session_id: self.session_id.clone(),
            instructions: self.instructions.clone(),
            history: history.clone(),
            tools: self.active_tools()?.definitions(),
            options: GenerationOptions {
                max_output_tokens: self.config.max_output_tokens,
                parallel_tool_calls: self.config.parallel_tool_calls,
            },
        };
        provider.capabilities().validate(&probe)?;
        let old_model = std::mem::replace(&mut self.model, model);
        let old_history = std::mem::replace(&mut self.history, history);
        if let Err(error) = self.persist_idle() {
            self.model = old_model;
            self.history = old_history;
            return Err(error);
        }
        self.provider = provider;
        Ok(())
    }
    /// Ends a pending task; its input, model responses and tool outcomes remain in the event archive.
    pub fn abandon_pending(&mut self) -> Result<(), ModelError> {
        if self.storage_poisoned {
            return Err(invalid("reopen_session_after_storage_failure"));
        }
        let Some(run) = self.current_run.clone() else {
            return Ok(());
        };
        if self.memory_journal.iter().any(|j| {
            j.ids.run_id == run.ids.run_id
                && matches!(j.state, JournalState::Intent | JournalState::Unknown)
                && j.effect != ToolEffect::Pure
        }) {
            return Err(invalid("unknown restricted tool outcome requires external reconciliation before abandoning"));
        }
        let lease = if let Some(store) = &self.store {
            Some(
                store
                    .acquire(
                        &self.session_id,
                        &uuid::Uuid::new_v4().to_string(),
                        self.config.lease_ttl_ms,
                    )
                    .map_err(store_error)?,
            )
        } else {
            None
        };
        let mut next = self.snapshot();
        let mut stats = run.stats;
        if run.phase == RunPhase::RequestingModel {
            stats.interrupted(run.last_usage.as_ref());
        }
        next.history.truncate(run.initial_history_len);
        next.session_stats.merge(&stats);
        next.current_run = None;
        next.last_report = Some(RunReport {
            session_id: self.session_id.clone(),
            run_id: run.ids.run_id,
            turn_id: run.ids.turn_id,
            status: RunStatus::Cancelled,
            reason: "abandoned".into(),
            final_answer: None,
            stats,
            elapsed_ms: now_ms().saturating_sub(run.started_at_ms).into(),
        });
        let mut discard = |_| {};
        let mut emitter = Emitter {
            snapshot: self.snapshot(),
            revision: self.revision,
            store: self.store.clone(),
            lease: lease.clone(),
            ids: run.ids,
            failure: None,
            hub: self.hub.clone(),
            cancellation: CancellationToken::new(),
            sink: &mut discard,
        };
        let committed = emitter.commit(
            next,
            vec![RuntimeEventKind::RunFinished {
                status: RunStatus::Cancelled,
                reason: "abandoned".into(),
            }],
            &[],
        );
        let released = match (&self.store, &lease) {
            (Some(store), Some(lease)) => store.release(lease).map_err(store_error),
            _ => Ok(()),
        };
        if let Err(error) = committed {
            self.storage_poisoned = self.store.is_some();
            return Err(error);
        }
        self.history = emitter.snapshot.history;
        self.session_stats = emitter.snapshot.session_stats;
        self.current_run = None;
        self.last_report = emitter.snapshot.last_report;
        self.sequence = emitter.snapshot.event_sequence;
        self.revision = emitter.revision;
        if let Err(error) = released {
            self.storage_poisoned = true;
            return Err(error);
        }
        Ok(())
    }
    fn snapshot(&self) -> SessionSnapshot {
        SessionSnapshot {
            schema_version: 1,
            session_id: self.session_id.clone(),
            model: self.model.clone(),
            instructions: self.instructions.clone(),
            environment_id: self.environment_id.clone(),
            workspace: self.workspace.clone(),
            host_data: self.host_data.clone(),
            active_tool_names: self.active_tool_names.clone(),
            history: self.history.clone(),
            seen_calls: self
                .seen_calls
                .iter()
                .map(|(p, c, m, id)| SeenCall {
                    provider: *p,
                    connection: c.clone(),
                    model: m.clone(),
                    call_id: id.clone(),
                })
                .collect(),
            run_counter: self.run_id,
            turn_counter: self.turn_id,
            event_sequence: self.sequence,
            session_stats: self.session_stats.clone(),
            current_run: self.current_run.clone(),
            last_report: self.last_report.clone(),
        }
    }
    fn persist_idle(&mut self) -> Result<(), ModelError> {
        if let Some(store) = &self.store {
            let owner = uuid::Uuid::new_v4().to_string();
            let lease = store
                .acquire(&self.session_id, &owner, self.config.lease_ttl_ms)
                .map_err(store_error)?;
            let result = store.commit(StoreCommit {
                lease: &lease,
                expected_revision: self.revision,
                snapshot: &self.snapshot(),
                events: &[],
                journal: &[],
            });
            let released = store.release(&lease);
            match result {
                Ok(revision) => self.revision = Some(revision),
                Err(error) => {
                    self.storage_poisoned = true;
                    return Err(store_error(error));
                }
            }
            if let Err(error) = released {
                self.storage_poisoned = true;
                return Err(store_error(error));
            }
        }
        Ok(())
    }
    pub async fn run(
        &mut self,
        prompt: &str,
        cancellation: &CancellationToken,
        sink: &mut (dyn FnMut(RuntimeEvent) + Send),
    ) -> RunReport {
        if self.storage_poisoned {
            return self.rejected(
                RunStatus::Failed,
                "reopen_session_after_storage_failure",
                None,
            );
        }
        if self.current_run.is_some() {
            return self.rejected(RunStatus::Stopped, "pending_run_requires_resume", None);
        }
        if prompt.trim().is_empty() {
            return self.rejected(RunStatus::Failed, "prompt is empty", None);
        }
        self.drive(Some(prompt), cancellation, sink).await
    }
    pub async fn resume(
        &mut self,
        cancellation: &CancellationToken,
        sink: &mut (dyn FnMut(RuntimeEvent) + Send),
    ) -> RunReport {
        if self.storage_poisoned {
            return self.rejected(
                RunStatus::Failed,
                "reopen_session_after_storage_failure",
                None,
            );
        }
        if self.current_run.is_none() {
            return self
                .last_report
                .clone()
                .unwrap_or_else(|| self.rejected(RunStatus::Stopped, "no_pending_run", None));
        }
        self.drive(None, cancellation, sink).await
    }
    fn rejected(&self, status: RunStatus, reason: &str, stats: Option<RunStats>) -> RunReport {
        RunReport {
            session_id: self.session_id.clone(),
            run_id: self.run_id,
            turn_id: self.turn_id,
            status,
            reason: reason.into(),
            final_answer: None,
            stats: stats.unwrap_or_default(),
            elapsed_ms: 0,
        }
    }
    async fn drive(
        &mut self,
        prompt: Option<&str>,
        external: &CancellationToken,
        sink: &mut (dyn FnMut(RuntimeEvent) + Send),
    ) -> RunReport {
        let start = Instant::now();
        let operation = external.child_token();
        let limiter = self.limiter.clone();
        let _permit = if let Some(limiter) = limiter {
            match limiter.acquire(&operation).await {
                Ok(p) => Some(p),
                Err(e) => return self.rejected(RunStatus::Cancelled, &e.to_string(), None),
            }
        } else {
            None
        };
        if operation.is_cancelled() {
            return self.rejected(RunStatus::Cancelled, "cancelled", None);
        }
        let lease = if let Some(store) = &self.store {
            let owner = uuid::Uuid::new_v4().to_string();
            match store.acquire(&self.session_id, &owner, self.config.lease_ttl_ms) {
                Ok(l) => Some(l),
                Err(e) => {
                    return self.rejected(RunStatus::Failed, &store_error(e).to_string(), None)
                }
            }
        } else {
            None
        };
        // Establish revision ownership before changing state or starting external work.
        if let (Some(store), Some(lease)) = (&self.store, &lease) {
            let result = store.commit(StoreCommit {
                lease,
                expected_revision: self.revision,
                snapshot: &self.snapshot(),
                events: &[],
                journal: &[],
            });
            match result {
                Ok(rev) => self.revision = Some(rev),
                Err(e) => {
                    let _ = store.release(lease);
                    return self.rejected(RunStatus::Failed, &store_error(e).to_string(), None);
                }
            }
        }
        if let Some(prompt) = prompt {
            self.run_id += 1;
            self.turn_id += 1;
            let active = match self.active_tools() {
                Ok(a) => a,
                Err(e) => {
                    if let (Some(s), Some(l)) = (&self.store, &lease) {
                        let _ = s.release(l);
                    }
                    return self.rejected(RunStatus::Failed, &e.to_string(), None);
                }
            };
            self.current_run = Some(RunCheckpoint {
                ids: ExecutionIds {
                    session_id: self.session_id.clone(),
                    run_id: self.run_id,
                    turn_id: self.turn_id,
                    step_id: 0,
                    attempt_id: 0,
                },
                phase: RunPhase::Ready,
                initial_history_len: self.history.len(),
                stats: RunStats::default(),
                active_tools: active,
                pending_calls: Vec::new(),
                next_tool: 0,
                retries: 0,
                started_at_ms: now_ms(),
                last_usage: None,
                returned_turn: None,
                returned_error: None,
                retry_not_before_ms: None,
            });
            self.history.push(ConversationItem::User {
                text: prompt.into(),
            });
        }
        let ids = self.current_run.as_ref().unwrap().ids.clone();
        let mut emitter = Emitter {
            snapshot: self.snapshot(),
            revision: self.revision,
            store: self.store.clone(),
            lease: lease.clone(),
            ids,
            failure: None,
            hub: self.hub.clone(),
            cancellation: operation.clone(),
            sink,
        };
        let lease_failed = Arc::new(AtomicBool::new(false));
        let heartbeat = if let (Some(store), Some(lease)) = (self.store.clone(), lease.clone()) {
            let ttl = self.config.lease_ttl_ms;
            let failed = lease_failed.clone();
            let stop = operation.clone();
            Some(tokio::spawn(async move {
                loop {
                    tokio::select! {biased; _=stop.cancelled()=>break,_=tokio::time::sleep(Duration::from_millis((ttl/3).max(1)))=>{}}
                    if store.renew(&lease, ttl).is_err() {
                        failed.store(true, Ordering::SeqCst);
                        stop.cancel();
                        break;
                    }
                }
            }))
        } else {
            None
        };
        let result = async {
            let initial = if let Some(prompt) = prompt {
                vec![
                    RuntimeEventKind::RunStarted,
                    RuntimeEventKind::UserMessage {
                        text: prompt.into(),
                    },
                ]
            } else {
                vec![RuntimeEventKind::RunResumed]
            };
            emitter
                .commit(self.snapshot(), initial, &[])
                .map_err(failed)?;
            if prompt.is_none() {
                self.recover_checkpoint(&mut emitter)?;
            }
            self.run_loop(&operation, &mut emitter).await
        }
        .await;
        let result = if let Some(error) = emitter.failure.clone() {
            Err(failed(error))
        } else if lease_failed.load(Ordering::SeqCst) {
            Err((RunStatus::Failed, "storage_lease_lost".into()))
        } else {
            result
        };
        let run = self.current_run.as_ref().unwrap().clone();
        let (status, reason, answer) = match result {
            Ok(text) => (RunStatus::Completed, "final_answer".to_owned(), Some(text)),
            Err((s, r)) => (s, r, None),
        };
        let keep_pending = matches!(status, RunStatus::Cancelled)
            || matches!(
                reason.as_str(),
                "model_timeout"
                    | "tool_timeout"
                    | "run_timeout"
                    | "tool_result_unknown"
                    | "approval_required"
                    | "storage_lease_lost"
            )
            || emitter.failure.is_some();
        if !keep_pending {
            if status != RunStatus::Completed {
                self.history.truncate(run.initial_history_len);
            }
            self.session_stats.merge(&run.stats);
            self.current_run = None;
        }
        let mut report = RunReport {
            session_id: self.session_id.clone(),
            run_id: run.ids.run_id,
            turn_id: run.ids.turn_id,
            status,
            reason,
            final_answer: answer,
            stats: run.stats,
            elapsed_ms: start.elapsed().as_millis(),
        };
        self.last_report = Some(report.clone());
        let final_event = if keep_pending {
            RuntimeEventKind::RunPaused {
                status: report.status.clone(),
                reason: report.reason.clone(),
            }
        } else {
            RuntimeEventKind::RunFinished {
                status: report.status.clone(),
                reason: report.reason.clone(),
            }
        };
        let final_write = emitter.commit(self.snapshot(), vec![final_event], &[]);
        if let Err(error) = final_write {
            report.status = RunStatus::Failed;
            report.reason = error.to_string();
            report.final_answer = None;
        }
        self.sequence = emitter.snapshot.event_sequence;
        self.revision = emitter.revision;
        if let Some(task) = heartbeat {
            task.abort();
            let _ = task.await;
        }
        if let (Some(store), Some(lease)) = (&self.store, &lease) {
            if let Err(error) = store.release(lease) {
                self.storage_poisoned = true;
                report.status = RunStatus::Failed;
                report.reason = store_error(error).to_string();
                report.final_answer = None;
            }
        }
        // A durable store failure requires reopening its authoritative checkpoint, not using dirty RAM.
        if emitter.failure.is_some() || lease_failed.load(Ordering::SeqCst) {
            self.storage_poisoned = true;
        }
        report
    }
    fn recover_checkpoint(&mut self, emitter: &mut Emitter<'_>) -> Result<(), (RunStatus, String)> {
        let run = self.current_run.as_mut().unwrap();
        if run.phase == RunPhase::RequestingModel {
            run.stats.interrupted(run.last_usage.as_ref());
            run.last_usage = None;
            run.phase = RunPhase::Ready;
            run.retries += 1;
        } else if run.phase == RunPhase::Interrupted {
            run.phase = if run.pending_calls.is_empty() {
                RunPhase::Ready
            } else {
                RunPhase::ExecutingTools
            };
        }
        emitter.ids = run.ids.clone();
        emitter.checkpoint(self.snapshot(), &[]).map_err(failed)
    }
    fn request_budget(&self) -> Result<Option<u64>, (RunStatus, String)> {
        let stats = &self.current_run.as_ref().unwrap().stats;
        if stats.attempts >= self.config.max_attempts {
            return Err(stopped("max_attempts"));
        }
        let remaining = if let Some(limit) = self.config.max_reported_tokens {
            if stats.unreported_attempts > 0 || stats.incomplete_usage_attempts > 0 {
                return Err(stopped("usage_unknown_under_token_budget"));
            }
            let value = limit.saturating_sub(stats.reported_total_tokens);
            if value == 0 {
                return Err(stopped("reported_token_budget"));
            }
            Some(value)
        } else {
            None
        };
        Ok(match (remaining, self.config.max_output_tokens) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, b) => b,
        })
    }
    fn remaining_timeout(&self, operation: Option<u64>) -> Option<Duration> {
        let remaining = self.config.run_timeout_ms.map(|limit| {
            limit.saturating_sub(
                now_ms().saturating_sub(self.current_run.as_ref().unwrap().started_at_ms),
            )
        });
        match (operation, remaining) {
            (Some(a), Some(b)) => Some(Duration::from_millis(a.min(b))),
            (Some(a), None) => Some(Duration::from_millis(a)),
            (None, Some(b)) => Some(Duration::from_millis(b)),
            (None, None) => None,
        }
    }
    fn check_control(&self, cancellation: &CancellationToken) -> Result<(), (RunStatus, String)> {
        if cancellation.is_cancelled() {
            return Err(cancelled());
        }
        if self.config.run_timeout_ms.is_some_and(|limit| {
            now_ms().saturating_sub(self.current_run.as_ref().unwrap().started_at_ms) >= limit
        }) {
            return Err(stopped("run_timeout"));
        }
        Ok(())
    }
    async fn run_loop(
        &mut self,
        cancellation: &CancellationToken,
        events: &mut Emitter<'_>,
    ) -> Result<String, (RunStatus, String)> {
        loop {
            self.check_control(cancellation)?;
            events.check().map_err(failed)?;
            if self.current_run.as_ref().unwrap().phase == RunPhase::ExecutingTools {
                self.execute_pending(cancellation, events).await?;
                let run = self.current_run.as_mut().unwrap();
                run.pending_calls.clear();
                run.next_tool = 0;
                run.phase = RunPhase::Ready;
                run.retries = 0;
                events.checkpoint(self.snapshot(), &[]).map_err(failed)?;
            }
            if self.current_run.as_ref().unwrap().phase == RunPhase::ModelReturned {
                if let Some(answer) = self.accept_model_turn(events)? {
                    return Ok(answer);
                }
                continue;
            }
            if self.current_run.as_ref().unwrap().phase == RunPhase::ModelFailed {
                self.accept_model_error(events)?;
                continue;
            }
            self.request_budget()?;
            if let Some(deadline) = self.current_run.as_ref().unwrap().retry_not_before_ms {
                let delay = deadline.saturating_sub(now_ms());
                tokio::select! {biased;
                    _=cancellation.cancelled()=>return Err(cancelled()),
                    _=wait_timeout(self.remaining_timeout(None))=>return Err(stopped("run_timeout")),
                    _=tokio::time::sleep(Duration::from_millis(delay))=>{}
                }
                self.current_run.as_mut().unwrap().retry_not_before_ms = None;
            }
            let budget = self.request_budget()?;
            let continuing_step = self.current_run.as_ref().unwrap().retries > 0;
            if !continuing_step {
                let active = self.active_tools().map_err(failed)?;
                let run = self.current_run.as_mut().unwrap();
                run.ids.step_id += 1;
                run.active_tools = active;
            }
            let capabilities = self.provider.capabilities();
            let mut request = ModelRequest {
                model: self.model.clone(),
                session_id: self.session_id.clone(),
                instructions: self.instructions.clone(),
                history: self.history.clone(),
                tools: self
                    .current_run
                    .as_ref()
                    .unwrap()
                    .active_tools
                    .definitions(),
                options: GenerationOptions {
                    max_output_tokens: self.config.max_output_tokens,
                    parallel_tool_calls: self.config.parallel_tool_calls,
                },
            };
            capabilities.validate(&request).map_err(failed)?;
            request.options.max_output_tokens = match (budget, capabilities.max_output_tokens) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, b) => b,
            };
            let plan = prepare_context(&request, &self.config.context).map_err(|e| {
                if e.message.starts_with("context_overflow") {
                    stopped("context_overflow")
                } else {
                    failed(e)
                }
            })?;
            let request = plan.request;
            {
                let run = self.current_run.as_mut().unwrap();
                run.stats.attempts += 1;
                if continuing_step {
                    run.stats.retries += 1;
                }
                run.ids.attempt_id = run.stats.attempts;
                run.phase = RunPhase::RequestingModel;
                run.last_usage = None;
                events.ids = run.ids.clone();
            }
            events.checkpoint(self.snapshot(), &[]).map_err(failed)?;
            events
                .emit(RuntimeEventKind::ContextPrepared {
                    estimate: plan.estimate,
                    compacted_turns: plan.compacted_turns,
                    planning_window_tokens: self.config.context.window_tokens,
                    reserved_output_tokens: Some(
                        self.config
                            .context
                            .reserve_output_tokens
                            .max(request.options.max_output_tokens.unwrap_or(0)),
                    ),
                })
                .map_err(failed)?;
            events
                .emit(RuntimeEventKind::ModelRequested)
                .map_err(failed)?;
            let provider = self.provider.clone();
            let timeout = self.remaining_timeout(self.config.model_timeout_ms);
            let mut observed = None;
            let result = {
                let mut receive = |event| {
                    if let ModelEvent::UsageUpdated { usage } = &event {
                        observed = Some(usage.clone());
                    }
                    let _ = events.emit(RuntimeEventKind::Model { event });
                };
                tokio::select! {biased;
                    _=cancellation.cancelled()=>Err(ModelError::cancelled()),
                    _=wait_timeout(timeout)=>Err(ModelError::new(ErrorKind::Timeout,"model_timeout")),
                    result=provider.generate(&request,cancellation,&mut receive)=>result,
                }
            };
            events.check().map_err(failed)?;
            match result {
                Ok(turn) => {
                    let run = self.current_run.as_mut().unwrap();
                    run.stats.responses += 1;
                    run.stats.record(Some(&turn.usage));
                    run.last_usage = None;
                    run.phase = RunPhase::ModelReturned;
                    run.retries = 0;
                    run.returned_turn = Some(turn.clone());
                    events
                        .commit(
                            self.snapshot(),
                            vec![RuntimeEventKind::ModelTurnReceived {
                                turn: Box::new(turn),
                            }],
                            &[],
                        )
                        .map_err(failed)?;
                }
                Err(mut error) => {
                    if error.usage.is_none() {
                        error.usage = observed.map(Box::new);
                    }
                    let run = self.current_run.as_mut().unwrap();
                    run.stats.interrupted(error.usage.as_deref());
                    run.phase = RunPhase::ModelFailed;
                    run.last_usage = None;
                    run.returned_error = Some(error.clone());
                    events
                        .commit(
                            self.snapshot(),
                            vec![RuntimeEventKind::ModelFailed { error }],
                            &[],
                        )
                        .map_err(failed)?;
                    self.accept_model_error(events)?;
                }
            };
        }
    }
    /// Consume a durably received failure. A crash cannot turn a terminal error into a fresh request.
    fn accept_model_error(&mut self, events: &mut Emitter<'_>) -> Result<(), (RunStatus, String)> {
        let run = self.current_run.as_mut().unwrap();
        let error = run
            .returned_error
            .take()
            .ok_or_else(|| failed(invalid("failed model checkpoint has no error")))?;
        run.phase = RunPhase::Ready;
        if error.kind == ErrorKind::Cancelled {
            run.retries += 1;
            return Err(cancelled());
        }
        if error.kind == ErrorKind::Timeout {
            run.retries += 1;
            return Err(stopped(
                if self.remaining_timeout(None) == Some(Duration::ZERO) {
                    "run_timeout"
                } else {
                    "model_timeout"
                },
            ));
        }
        if !error.retryable || run.retries >= self.config.max_retries {
            return Err(failed(error));
        }
        self.request_budget()?;
        if error.retry_after_ms.is_some_and(|delay| delay > 60_000) {
            return Err(stopped("retry_delay_exceeds_limit"));
        }
        let run = self.current_run.as_mut().unwrap();
        let delay = self
            .config
            .retry_base_ms
            .saturating_mul(1u64 << run.retries.min(5))
            .min(10_000)
            .max(error.retry_after_ms.unwrap_or(0));
        run.retries += 1;
        run.retry_not_before_ms = Some(now_ms().saturating_add(delay));
        events
            .commit(
                self.snapshot(),
                vec![RuntimeEventKind::RetryWaiting { delay_ms: delay }],
                &[],
            )
            .map_err(failed)
    }
    fn accept_model_turn(
        &mut self,
        events: &mut Emitter<'_>,
    ) -> Result<Option<String>, (RunStatus, String)> {
        let run = self.current_run.as_mut().unwrap();
        let turn = run
            .returned_turn
            .take()
            .ok_or_else(|| failed(invalid("returned model checkpoint has no response")))?;
        run.phase = RunPhase::Ready;
        if let Some(replay) = &turn.replay {
            if replay.scope.provider != self.model.provider
                || replay.scope.connection != self.model.connection
                || replay.scope.model != self.model.model
                || replay.scope.session_id != self.session_id
            {
                return Err(failed(ModelError::new(
                    ErrorKind::Protocol,
                    "provider replay scope mismatch",
                )));
            }
        }
        match &turn.stop_reason {
            StopReason::FinalAnswer if turn.calls.is_empty() => {
                let answer = turn.text.clone();
                self.history.push(ConversationItem::Assistant {
                    turn: Box::new(turn),
                });
                return Ok(Some(answer));
            }
            StopReason::ToolCalls if !turn.calls.is_empty() => {}
            StopReason::Refused => return Err((RunStatus::Refused, "model_refused".into())),
            StopReason::OutputLimit => return Err(stopped("output_limit")),
            StopReason::Incomplete => return Err(stopped("incomplete_response")),
            StopReason::Cancelled => {
                self.current_run.as_mut().unwrap().retries += 1;
                return Err(cancelled());
            }
            StopReason::ProviderOther(_) => return Err(stopped("unrecognized_provider_stop")),
            _ => return Err((RunStatus::Failed, "inconsistent_model_turn".into())),
        }
        if !self.config.parallel_tool_calls && turn.calls.len() > 1 {
            return Err(stopped("parallel_calls_not_enabled"));
        }
        self.request_budget()?;
        let mut ids = HashSet::new();
        for call in &turn.calls {
            if call.id.is_empty()
                || call.name.is_empty()
                || !ids.insert(call.id.clone())
                || self.seen_calls.contains(&self.call_key(call))
            {
                return Err((
                    RunStatus::Failed,
                    "duplicate_or_invalid_tool_call_id".into(),
                ));
            }
        }
        let run = self.current_run.as_mut().unwrap();
        run.pending_calls = turn.calls.clone();
        run.next_tool = 0;
        run.phase = RunPhase::ExecutingTools;
        self.history.push(ConversationItem::Assistant {
            turn: Box::new(turn),
        });
        events.checkpoint(self.snapshot(), &[]).map_err(failed)?;
        Ok(None)
    }
    async fn execute_pending(
        &mut self,
        cancellation: &CancellationToken,
        events: &mut Emitter<'_>,
    ) -> Result<(), (RunStatus, String)> {
        loop {
            self.check_control(cancellation)?;
            let run = self.current_run.as_ref().unwrap();
            if run.next_tool >= run.pending_calls.len() {
                return Ok(());
            }
            let call = run.pending_calls[run.next_tool].clone();
            let ids = run.ids.clone();
            let key = format!("{}:{}:{}", ids.run_id, ids.step_id, call.id);
            if let Some(entry) = self
                .memory_journal
                .iter()
                .find(|entry| entry.key == key)
                .cloned()
            {
                if matches!(entry.state, JournalState::Intent | JournalState::Unknown) {
                    if entry.state == JournalState::Intent {
                        let mut unknown = entry;
                        unknown.state = JournalState::Unknown;
                        unknown.updated_at_ms = now_ms();
                        self.save_journal(events, unknown)?;
                    }
                    events
                        .emit(RuntimeEventKind::ToolUnknown {
                            call_id: call.id.clone(),
                        })
                        .map_err(failed)?;
                    return Err(stopped("tool_result_unknown"));
                }
                let result = entry
                    .result
                    .ok_or_else(|| failed(invalid("terminal journal entry has no result")))?;
                self.history.push(ConversationItem::ToolResult { result });
                self.current_run.as_mut().unwrap().next_tool += 1;
                events.checkpoint(self.snapshot(), &[]).map_err(failed)?;
                continue;
            }
            // Recovery always precedes budgets: an unknown outcome cannot be discarded at a limit.
            let run = self.current_run.as_ref().unwrap();
            if self
                .config
                .max_tool_calls
                .is_some_and(|cap| run.stats.tool_attempts >= cap)
            {
                return Err(stopped("max_tool_calls"));
            }
            self.request_budget()?;
            let active = self.current_run.as_ref().unwrap().active_tools.clone();
            let prepared = self.executor.prepare(&call, &active);
            let execution = ExecutionContext {
                ids: ids.clone(),
                environment_id: self.environment_id.clone(),
                workspace: self.workspace.clone(),
            };
            let authorization = prepared
                .as_ref()
                .ok()
                .map(|prepared| self.policy.authorize(prepared, &execution));
            if authorization
                .as_ref()
                .is_some_and(|a| a.status == AuthorizationStatus::ApprovalRequired)
            {
                events
                    .emit(RuntimeEventKind::AuthorizationChecked {
                        call_id: call.id.clone(),
                        authorization: authorization.unwrap(),
                    })
                    .map_err(failed)?;
                return Err(stopped("approval_required"));
            }
            let mut entry = ToolJournalEntry {
                key,
                ids,
                call: call.clone(),
                effect: prepared
                    .as_ref()
                    .map(|p| p.descriptor.effect)
                    .unwrap_or(ToolEffect::Pure),
                prepared: prepared.clone().ok(),
                authorization: authorization.clone(),
                state: JournalState::Intent,
                result: None,
                updated_at_ms: now_ms(),
            };
            self.seen_calls.insert(self.call_key(&call));
            self.current_run.as_mut().unwrap().stats.tool_attempts += 1;
            let decisions = authorization
                .iter()
                .map(|authorization| RuntimeEventKind::AuthorizationChecked {
                    call_id: call.id.clone(),
                    authorization: authorization.clone(),
                })
                .collect();
            self.save_journal_with(events, entry.clone(), decisions)?;
            let outcome = match prepared {
                Err(result) => ToolOutcome {
                    status: ToolOutcomeStatus::Denied,
                    result,
                },
                Ok(prepared) => {
                    // Recheck after the durable intent: revocation/expiry must not be bypassed by disk latency.
                    let fresh = self.policy.authorize(&prepared, &execution);
                    entry.authorization = Some(fresh.clone());
                    entry.updated_at_ms = now_ms();
                    self.save_journal_with(
                        events,
                        entry.clone(),
                        vec![RuntimeEventKind::AuthorizationChecked {
                            call_id: call.id.clone(),
                            authorization: fresh.clone(),
                        }],
                    )?;
                    if !fresh.matches(&prepared, &execution, now_ms()) {
                        ToolOutcome::denied(
                            &call,
                            if fresh.status == AuthorizationStatus::ApprovalRequired {
                                "approval required"
                            } else {
                                "permission denied"
                            },
                        )
                    } else {
                        events.checkpoint(self.snapshot(), &[]).map_err(failed)?;
                        events
                            .emit(RuntimeEventKind::ToolStarted {
                                call_id: call.id.clone(),
                                name: call.name.clone(),
                            })
                            .map_err(failed)?;
                        let context = ToolExecutionContext {
                            execution,
                            authorization: fresh,
                        };
                        let executor = self.executor.clone();
                        let tool_cancel = cancellation.child_token();
                        let timeout = self.remaining_timeout(self.config.tool_timeout_ms);
                        let result = tokio::select! {biased;
                            _=cancellation.cancelled()=>None,
                            _=wait_timeout(timeout)=>None,
                            outcome=executor.execute(&prepared,&context,&tool_cancel)=>Some(outcome),
                        };
                        match result {
                            Some(outcome) => outcome,
                            None => {
                                tool_cancel.cancel();
                                let status = if prepared.descriptor.effect == ToolEffect::Pure {
                                    ToolOutcomeStatus::Cancelled
                                } else {
                                    ToolOutcomeStatus::Unknown
                                };
                                ToolOutcome {
                                    status,
                                    result: ToolResult::failure(
                                        &call,
                                        if cancellation.is_cancelled() {
                                            "tool cancelled"
                                        } else {
                                            "tool timeout"
                                        },
                                    ),
                                }
                            }
                        }
                    }
                }
            };
            if outcome.result.call_id != call.id
                || outcome.result.name != call.name
                || ((outcome.status == ToolOutcomeStatus::Succeeded) == outcome.result.is_error)
            {
                entry.state = JournalState::Unknown;
                self.save_journal_with(
                    events,
                    entry,
                    vec![RuntimeEventKind::ToolUnknown {
                        call_id: call.id.clone(),
                    }],
                )?;
                return Err(stopped("tool_result_unknown"));
            }
            entry.state = match outcome.status {
                ToolOutcomeStatus::Succeeded => JournalState::Succeeded,
                ToolOutcomeStatus::Failed => JournalState::Failed,
                ToolOutcomeStatus::Denied => JournalState::Denied,
                ToolOutcomeStatus::Cancelled => JournalState::Cancelled,
                ToolOutcomeStatus::Unknown => JournalState::Unknown,
            };
            entry.result = Some(outcome.result.clone());
            entry.updated_at_ms = now_ms();
            if outcome.status == ToolOutcomeStatus::Unknown {
                self.save_journal_with(
                    events,
                    entry,
                    vec![RuntimeEventKind::ToolUnknown { call_id: call.id }],
                )?;
                return Err(stopped("tool_result_unknown"));
            }
            let run = self.current_run.as_mut().unwrap();
            if outcome.result.is_error {
                run.stats.tool_failures += 1;
            } else {
                run.stats.tool_successes += 1;
            }
            run.next_tool += 1;
            self.history.push(ConversationItem::ToolResult {
                result: outcome.result.clone(),
            });
            self.save_journal_with(
                events,
                entry,
                vec![RuntimeEventKind::ToolFinished {
                    result: outcome.result,
                }],
            )?;
            if outcome.status == ToolOutcomeStatus::Cancelled {
                return Err(if cancellation.is_cancelled() {
                    cancelled()
                } else {
                    stopped("tool_timeout")
                });
            }
        }
    }
    fn save_journal(
        &mut self,
        events: &mut Emitter<'_>,
        entry: ToolJournalEntry,
    ) -> Result<(), (RunStatus, String)> {
        self.save_journal_with(events, entry, Vec::new())
    }
    fn save_journal_with(
        &mut self,
        events: &mut Emitter<'_>,
        entry: ToolJournalEntry,
        kinds: Vec<RuntimeEventKind>,
    ) -> Result<(), (RunStatus, String)> {
        events
            .commit(self.snapshot(), kinds, std::slice::from_ref(&entry))
            .map_err(failed)?;
        if let Some(old) = self.memory_journal.iter_mut().find(|j| j.key == entry.key) {
            *old = entry;
        } else {
            self.memory_journal.push(entry);
        }
        Ok(())
    }
    fn call_key(&self, call: &ToolCall) -> (ProviderKind, String, String, String) {
        (
            self.model.provider,
            self.model.connection.clone(),
            self.model.model.clone(),
            call.id.clone(),
        )
    }
}
async fn wait_timeout(timeout: Option<Duration>) {
    match timeout {
        Some(timeout) => tokio::time::sleep(timeout).await,
        None => std::future::pending::<()>().await,
    }
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}
fn invalid(message: &str) -> ModelError {
    ModelError::new(ErrorKind::InvalidRequest, message)
}
fn store_error(error: StoreError) -> ModelError {
    ModelError::new(ErrorKind::Provider, format!("session storage: {error}"))
}
fn stopped(reason: &str) -> (RunStatus, String) {
    (RunStatus::Stopped, reason.into())
}
fn cancelled() -> (RunStatus, String) {
    (RunStatus::Cancelled, "cancelled".into())
}
fn failed(error: ModelError) -> (RunStatus, String) {
    (RunStatus::Failed, error.to_string())
}
