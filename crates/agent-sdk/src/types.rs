use agent_core::{RunReport, RuntimeEvent};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const API_VERSION: u32 = 1;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CreateSession {
    pub id: String,
    pub workspace: Option<String>,
    pub profile: String,
    pub connection: String,
    #[serde(default)]
    pub worker: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StartRun {
    pub request_id: String,
    pub prompt: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalRequest {
    pub request_id: String,
    pub fingerprint: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunRequest {
    pub request_id: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunReceipt {
    pub session_id: String,
    pub request_id: String,
    pub already_exists: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingApproval {
    pub fingerprint: String,
    pub tool_name: String,
    pub arguments: Value,
    pub environment_id: String,
    pub workspace: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionView {
    pub id: String,
    pub state: String,
    pub request_id: Option<String>,
    /// The current durable admission's expected Runtime identity. It is present
    /// even before the first checkpoint, and never inferred from an old report.
    #[serde(default)]
    pub run_id: Option<u64>,
    pub report: Option<RunReport>,
    pub pending: Option<PendingApproval>,
    /// True only after the in-process run returned and no restricted intent or
    /// unknown outcome remains. It is never inferred from a cancellation request.
    pub cleanup_confirmed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EventPage {
    pub events: Vec<RuntimeEvent>,
    pub next_cursor: u64,
    pub has_more: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
    #[serde(skip)]
    pub status: u16,
}
impl ApiError {
    pub fn new(status: u16, code: &str, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
        }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(400, "invalid_request", message)
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(409, "conflict", message)
    }
    pub fn internal() -> Self {
        Self::new(
            500,
            "host_error",
            "host operation failed; inspect private host state",
        )
    }
}
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for ApiError {}
pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectionInfo {
    pub id: String,
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
}
/// Safe display metadata. Credentials, endpoints and environment are never exposed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostCatalog {
    pub product: String,
    pub version: String,
    pub connections: Vec<ConnectionInfo>,
    pub profiles: Vec<String>,
    pub workspaces: Vec<String>,
    pub workers: Vec<String>,
    pub max_prompt_bytes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability_config: Option<CapabilityConfig>,
}

/// Display-only host configuration. Do not serialize connection endpoints,
/// commands, environment names, credentials, raw schemas or skill contents.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CapabilityConfig {
    pub mcp_servers: Vec<McpConfigInfo>,
    pub profiles: Vec<ProfileCapabilityInfo>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpConfigInfo {
    pub id: String,
    pub transport: String,
    pub service_enabled: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfileCapabilityInfo {
    pub profile: String,
    pub selected_tools: Vec<String>,
    pub configured_skills: Vec<String>,
    pub project_instructions: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionToolInfo {
    pub name: String,
    pub effect: agent_protocol::ToolEffect,
    pub parallel_safe: bool,
    pub selected: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionCapabilities {
    pub session_id: String,
    /// "loaded", "unloaded" or "configuration_mismatch". Never a health probe.
    pub status: String,
    pub profile: String,
    pub worker: Option<String>,
    pub tools: Vec<SessionToolInfo>,
    pub loaded_skills: Vec<String>,
    pub loaded_source_count: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionIndexItem {
    pub metadata: SessionMetadata,
    pub config: CreateSession,
    /// An index snapshot; open the session to inspect its exact current approval.
    pub view: SessionView,
    /// At most 240 Unicode characters; the complete prompt remains in events/receipt.
    pub last_prompt: Option<String>,
    pub event_cursor: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionPage {
    pub sessions: Vec<SessionIndexItem>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}
/// A read-only admission record. A missing record is not permission to replay.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RequestRecord {
    pub session_id: String,
    pub request_id: String,
    pub prompt: String,
    pub admitted: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionMetadata {
    pub title: Option<String>,
    pub archived: bool,
    pub revision: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateSessionMetadata {
    pub title: Option<String>,
    pub archived: bool,
    pub expected_revision: u64,
}
