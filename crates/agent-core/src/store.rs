//! Atomic durable checkpoint/journal contract. Core never opens a database or files.
use crate::{RunReport, RunStats, RuntimeEvent};
use agent_protocol::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoreErrorKind {
    Busy,
    Conflict,
    LeaseLost,
    Corrupt,
    UnsupportedVersion,
    Io,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoreError {
    pub kind: StoreErrorKind,
    pub message: String,
}
impl StoreError {
    pub fn new(kind: StoreErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}
impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}
impl std::error::Error for StoreError {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreLease {
    pub session_id: String,
    pub owner: String,
    pub epoch: u64,
    pub expires_at_ms: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SeenCall {
    pub provider: ProviderKind,
    pub connection: String,
    pub model: String,
    pub call_id: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPhase {
    Ready,
    RequestingModel,
    ModelReturned,
    ModelFailed,
    ExecutingTools,
    Interrupted,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunCheckpoint {
    pub ids: ExecutionIds,
    pub phase: RunPhase,
    pub initial_history_len: usize,
    pub stats: RunStats,
    pub active_tools: ActiveToolSet,
    pub pending_calls: Vec<ToolCall>,
    pub next_tool: usize,
    pub retries: u64,
    pub started_at_ms: u64,
    pub last_usage: Option<Usage>,
    pub returned_turn: Option<ModelTurn>,
    pub returned_error: Option<ModelError>,
    pub retry_not_before_ms: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub schema_version: u32,
    pub session_id: String,
    pub model: ModelRef,
    pub instructions: Option<String>,
    pub environment_id: String,
    pub workspace: Option<String>,
    /// Opaque, immutable host configuration. Never interpreted as model authority.
    #[serde(default)]
    pub host_data: std::collections::BTreeMap<String, String>,
    pub active_tool_names: Option<Vec<String>>,
    pub history: Vec<ConversationItem>,
    pub seen_calls: Vec<SeenCall>,
    pub run_counter: u64,
    pub turn_counter: u64,
    pub event_sequence: u64,
    pub session_stats: RunStats,
    pub current_run: Option<RunCheckpoint>,
    pub last_report: Option<RunReport>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredSession {
    pub revision: u64,
    pub snapshot: SessionSnapshot,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JournalState {
    Intent,
    Succeeded,
    Failed,
    Denied,
    Cancelled,
    Unknown,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolJournalEntry {
    pub key: String,
    pub ids: ExecutionIds,
    pub call: ToolCall,
    pub prepared: Option<PreparedToolCall>,
    pub authorization: Option<AuthorizationRecord>,
    pub effect: ToolEffect,
    pub state: JournalState,
    pub result: Option<ToolResult>,
    pub updated_at_ms: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionSummary {
    pub session_id: String,
    pub model: ModelRef,
    pub revision: u64,
    pub run_counter: u64,
    pub has_pending_run: bool,
    pub updated_at_ms: u64,
}
pub struct StoreCommit<'a> {
    pub lease: &'a StoreLease,
    pub expected_revision: Option<u64>,
    pub snapshot: &'a SessionSnapshot,
    pub events: &'a [RuntimeEvent],
    pub journal: &'a [ToolJournalEntry],
}

/// Implementations must commit snapshot, ordered events, run indexes and journal atomically.
pub trait SessionStore: Send + Sync {
    fn load(&self, session_id: &str) -> Result<Option<StoredSession>, StoreError>;
    fn list(&self) -> Result<Vec<SessionSummary>, StoreError>;
    fn acquire(&self, session_id: &str, owner: &str, ttl_ms: u64)
        -> Result<StoreLease, StoreError>;
    fn renew(&self, lease: &StoreLease, ttl_ms: u64) -> Result<StoreLease, StoreError>;
    fn release(&self, lease: &StoreLease) -> Result<(), StoreError>;
    fn commit(&self, transaction: StoreCommit<'_>) -> Result<u64, StoreError>;
    fn events(
        &self,
        session_id: &str,
        after_sequence: u64,
        limit: usize,
    ) -> Result<Vec<RuntimeEvent>, StoreError>;
    fn journal(&self, session_id: &str) -> Result<Vec<ToolJournalEntry>, StoreError>;
}
