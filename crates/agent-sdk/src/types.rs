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
