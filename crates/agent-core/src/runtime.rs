use crate::{CancellationToken, ModelProvider, ToolExecutor};
use agent_protocol::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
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
        }
    }
}
impl RuntimeConfig {
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.max_attempts == 0
            || self.max_reported_tokens == Some(0)
            || self.max_output_tokens == Some(0)
        {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "runtime budgets must be positive",
            ));
        }
        Ok(())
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
    fn merge(&mut self, other: &Self) {
        macro_rules! add { ($($field:ident),+) => { $(self.$field = self.$field.saturating_add(other.$field);)+ }; }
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
    pub step: u64,
    pub attempt: u64,
    pub sequence: u64,
    pub event: RuntimeEventKind,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuntimeEventKind {
    RunStarted,
    Model { event: ModelEvent },
    ModelFailed { error: ModelError },
    RetryWaiting { delay_ms: u64 },
    ToolStarted { call_id: String, name: String },
    ToolFinished { result: ToolResult },
    RunFinished { status: RunStatus, reason: String },
}
struct Emitter<'a> {
    session: String,
    run: u64,
    step: u64,
    attempt: u64,
    sequence: u64,
    sink: &'a mut (dyn FnMut(RuntimeEvent) + Send),
}
impl Emitter<'_> {
    fn emit(&mut self, event: RuntimeEventKind) {
        self.sequence += 1;
        (self.sink)(RuntimeEvent {
            version: 1,
            session_id: self.session.clone(),
            run_id: self.run,
            step: self.step,
            attempt: self.attempt,
            sequence: self.sequence,
            event,
        });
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
    config: RuntimeConfig,
    history: Vec<ConversationItem>,
    seen_calls: HashSet<(ProviderKind, String, String, String)>,
    run_id: u64,
    session_stats: RunStats,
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
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "session, connection and model must be nonempty",
            ));
        }
        Ok(Self {
            model,
            session_id,
            instructions,
            provider,
            executor,
            config,
            history: Vec::new(),
            seen_calls: HashSet::new(),
            run_id: 0,
            session_stats: RunStats::default(),
        })
    }
    pub fn model(&self) -> &ModelRef {
        &self.model
    }
    pub fn history(&self) -> &[ConversationItem] {
        &self.history
    }
    pub fn session_stats(&self) -> &RunStats {
        &self.session_stats
    }
    pub fn reset_context(&mut self) {
        self.history.clear();
    }
    /// Only callable between runs. Rust's exclusive mutable borrow excludes in-flight switching.
    /// VisibleConversation intentionally transfers only user messages and final visible answers.
    pub fn switch_provider(
        &mut self,
        model: ModelRef,
        provider: Arc<dyn ModelProvider>,
        policy: SwitchPolicy,
    ) -> Result<(), ModelError> {
        if model.connection.is_empty() || model.model.is_empty() {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "connection and model must be nonempty",
            ));
        }
        let mut pending = HashSet::new();
        for item in &self.history {
            match item {
                ConversationItem::Assistant { turn } => {
                    for call in &turn.calls {
                        pending.insert(call.id.clone());
                    }
                }
                ConversationItem::ToolResult { result } => {
                    pending.remove(&result.call_id);
                }
                _ => {}
            }
        }
        if !pending.is_empty() {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "cannot switch with unresolved tool calls",
            ));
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
            tools: self.executor.definitions(),
            options: GenerationOptions {
                max_output_tokens: self.config.max_output_tokens,
                parallel_tool_calls: self.config.parallel_tool_calls,
            },
        };
        provider.capabilities().validate(&probe)?;
        self.history = history;
        self.model = model;
        self.provider = provider;
        Ok(())
    }
    pub async fn run(
        &mut self,
        prompt: &str,
        cancellation: &CancellationToken,
        sink: &mut (dyn FnMut(RuntimeEvent) + Send),
    ) -> RunReport {
        self.run_id += 1;
        let start = Instant::now();
        let checkpoint = self.history.len();
        let mut events = Emitter {
            session: self.session_id.clone(),
            run: self.run_id,
            step: 0,
            attempt: 0,
            sequence: 0,
            sink,
        };
        let mut stats = RunStats::default();
        events.emit(RuntimeEventKind::RunStarted);
        let outcome = if prompt.trim().is_empty() {
            Err((RunStatus::Failed, "prompt is empty".into()))
        } else {
            self.history.push(ConversationItem::User {
                text: prompt.into(),
            });
            self.run_loop(cancellation, &mut events, &mut stats).await
        };
        let (status, reason, final_answer) = match outcome {
            Ok(text) => (RunStatus::Completed, "final_answer".to_owned(), Some(text)),
            Err((status, reason)) => {
                self.history.truncate(checkpoint);
                (status, reason, None)
            }
        };
        self.session_stats.merge(&stats);
        events.emit(RuntimeEventKind::RunFinished {
            status: status.clone(),
            reason: reason.clone(),
        });
        RunReport {
            session_id: self.session_id.clone(),
            run_id: self.run_id,
            status,
            reason,
            final_answer,
            stats,
            elapsed_ms: start.elapsed().as_millis(),
        }
    }
    fn request_budget(&self, stats: &RunStats) -> Result<Option<u64>, (RunStatus, String)> {
        if stats.attempts >= self.config.max_attempts {
            return Err(stopped("max_attempts"));
        }
        let remaining = if let Some(limit) = self.config.max_reported_tokens {
            if stats.unreported_attempts > 0 || stats.incomplete_usage_attempts > 0 {
                return Err(stopped("usage_unknown_under_token_budget"));
            }
            let remaining = limit.saturating_sub(stats.reported_total_tokens);
            if remaining == 0 {
                return Err(stopped("reported_token_budget"));
            }
            Some(remaining)
        } else {
            None
        };
        Ok(match (remaining, self.config.max_output_tokens) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, b) => b,
        })
    }
    async fn run_loop(
        &mut self,
        cancellation: &CancellationToken,
        events: &mut Emitter<'_>,
        stats: &mut RunStats,
    ) -> Result<String, (RunStatus, String)> {
        loop {
            if cancellation.is_cancelled() {
                return Err(cancelled());
            }
            events.step += 1;
            let active = self.executor.definitions();
            let active_names: HashSet<_> = active.iter().map(|t| t.name.clone()).collect();
            let mut retries = 0u64;
            let turn = loop {
                let budget_output_tokens = self.request_budget(stats)?;
                let capabilities = self.provider.capabilities();
                let mut request = ModelRequest {
                    model: self.model.clone(),
                    session_id: self.session_id.clone(),
                    instructions: self.instructions.clone(),
                    history: self.history.clone(),
                    tools: active.clone(),
                    options: GenerationOptions {
                        max_output_tokens: self.config.max_output_tokens,
                        parallel_tool_calls: self.config.parallel_tool_calls,
                    },
                };
                capabilities.validate(&request).map_err(failed)?;
                request.options.max_output_tokens =
                    match (budget_output_tokens, capabilities.max_output_tokens) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (Some(a), None) => Some(a),
                        (None, b) => b,
                    };
                stats.attempts += 1;
                if retries > 0 {
                    stats.retries += 1;
                }
                events.attempt = stats.attempts;
                let provider = Arc::clone(&self.provider);
                let mut observed_usage = None;
                let result = {
                    let mut model_events = |event| {
                        if let ModelEvent::UsageUpdated { usage } = &event {
                            observed_usage = Some(usage.clone());
                        }
                        events.emit(RuntimeEventKind::Model { event });
                    };
                    tokio::select! {
                        biased;
                        _ = cancellation.cancelled() => Err(ModelError::cancelled()),
                        result = provider.generate(&request, cancellation, &mut model_events) => result,
                    }
                };
                match result {
                    Ok(turn) => {
                        stats.responses += 1;
                        stats.record(Some(&turn.usage));
                        if let Some(replay) = &turn.replay {
                            request
                                .validate_replay(replay, &replay.scope.protocol_version)
                                .map_err(failed)?;
                        }
                        break turn;
                    }
                    Err(mut error) => {
                        if error.usage.is_none() {
                            error.usage = observed_usage.map(Box::new);
                        }
                        stats.record(error.usage.as_deref());
                        if error.usage.as_ref().is_some_and(|u| {
                            u.source == UsageSource::Reported && u.total().is_some()
                        }) {
                            stats.incomplete_usage_attempts += 1;
                        }
                        events.emit(RuntimeEventKind::ModelFailed {
                            error: error.clone(),
                        });
                        if error.kind == ErrorKind::Cancelled {
                            return Err(cancelled());
                        }
                        if !error.retryable || retries >= self.config.max_retries {
                            return Err(failed(error));
                        }
                        self.request_budget(stats)?;
                        let delay = self
                            .config
                            .retry_base_ms
                            .saturating_mul(1u64 << retries.min(5))
                            .min(10_000)
                            .max(error.retry_after_ms.unwrap_or(0));
                        events.emit(RuntimeEventKind::RetryWaiting { delay_ms: delay });
                        tokio::select! {
                            biased;
                            _ = cancellation.cancelled() => return Err(cancelled()),
                            _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
                        }
                        retries += 1;
                    }
                }
            };
            if cancellation.is_cancelled() {
                return Err(cancelled());
            }
            match &turn.stop_reason {
                StopReason::FinalAnswer if turn.calls.is_empty() => {
                    let answer = turn.text.clone();
                    self.history.push(ConversationItem::Assistant {
                        turn: Box::new(turn),
                    });
                    return Ok(answer);
                }
                StopReason::ToolCalls if !turn.calls.is_empty() => {}
                StopReason::Refused => return Err((RunStatus::Refused, "model_refused".into())),
                StopReason::OutputLimit => return Err(stopped("output_limit")),
                StopReason::Incomplete => return Err(stopped("incomplete_response")),
                StopReason::Cancelled => return Err(cancelled()),
                StopReason::ProviderOther(_) => return Err(stopped("unrecognized_provider_stop")),
                _ => return Err((RunStatus::Failed, "inconsistent_model_turn".into())),
            }
            if !self.config.parallel_tool_calls && turn.calls.len() > 1 {
                return Err(stopped("parallel_calls_not_enabled"));
            }
            // Do not execute a tool whose result cannot be returned within the configured budget.
            self.request_budget(stats)?;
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
            let calls = turn.calls.clone();
            self.history.push(ConversationItem::Assistant {
                turn: Box::new(turn),
            });
            // Calls may be generated together, but execution remains serial until scheduling policy exists.
            for call in calls {
                if cancellation.is_cancelled() {
                    return Err(cancelled());
                }
                self.seen_calls.insert(self.call_key(&call));
                events.emit(RuntimeEventKind::ToolStarted {
                    call_id: call.id.clone(),
                    name: call.name.clone(),
                });
                stats.tool_attempts += 1;
                let result = if active_names.contains(&call.name) {
                    self.executor.execute(&call)
                } else {
                    ToolResult::failure(&call, "tool is not in the active tool set")
                };
                if result.call_id != call.id || result.name != call.name {
                    return Err((RunStatus::Failed, "tool_result_correlation_mismatch".into()));
                }
                if result.is_error {
                    stats.tool_failures += 1;
                } else {
                    stats.tool_successes += 1;
                }
                events.emit(RuntimeEventKind::ToolFinished {
                    result: result.clone(),
                });
                self.history.push(ConversationItem::ToolResult { result });
            }
        }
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
fn stopped(reason: &str) -> (RunStatus, String) {
    (RunStatus::Stopped, reason.into())
}
fn cancelled() -> (RunStatus, String) {
    (RunStatus::Cancelled, "cancelled".into())
}
fn failed(error: ModelError) -> (RunStatus, String) {
    (RunStatus::Failed, error.to_string())
}
