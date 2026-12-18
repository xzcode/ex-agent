use crate::{ToolCall, ToolDefinition, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Stable within a durable session. Retried requests keep step_id and get a new attempt_id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionIds {
    pub session_id: String,
    pub run_id: u64,
    pub turn_id: u64,
    pub step_id: u64,
    pub attempt_id: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolEffect {
    Pure,
    ReadOnly,
    SideEffect,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolDescriptor {
    pub definition: ToolDefinition,
    pub revision: u64,
    pub effect: ToolEffect,
    pub parallel_safe: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ActiveToolSet {
    pub revision: u64,
    pub tools: Vec<ToolDescriptor>,
}
impl ActiveToolSet {
    pub fn definitions(&self) -> Vec<ToolDefinition> {
        self.tools.iter().map(|t| t.definition.clone()).collect()
    }
    pub fn contains(&self, name: &str) -> bool {
        self.tools.iter().any(|t| t.definition.name == name)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AccessRequest {
    ReadPath {
        path: String,
    },
    WritePath {
        path: String,
    },
    Network {
        url: String,
    },
    Process {
        program: String,
        args: Vec<String>,
    },
    Mcp {
        server_id: String,
        configuration_digest: String,
        tool_name: String,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreparedToolCall {
    pub call: ToolCall,
    pub descriptor: ToolDescriptor,
    pub arguments: Value,
    pub requirements: Vec<AccessRequest>,
    pub active_revision: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionContext {
    pub ids: ExecutionIds,
    pub environment_id: String,
    pub workspace: Option<String>,
}
impl PreparedToolCall {
    pub fn fingerprint(&self, context: &ExecutionContext) -> String {
        // serde_json uses sorted object keys without preserve_order; include all scope/action fields.
        let bytes = serde_json::to_vec(&(self, context))
            .expect("protocol structs serialize without fallible map keys");
        format!("{:x}", Sha256::digest(bytes))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorizationStatus {
    Allowed,
    Denied,
    ApprovalRequired,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizationRecord {
    pub status: AuthorizationStatus,
    pub policy_id: String,
    pub action_fingerprint: String,
    pub environment_id: String,
    pub approval_id: Option<String>,
    pub expires_at_ms: Option<u64>,
    pub reason: String,
}
impl AuthorizationRecord {
    pub fn matches(
        &self,
        prepared: &PreparedToolCall,
        context: &ExecutionContext,
        now_ms: u64,
    ) -> bool {
        self.status == AuthorizationStatus::Allowed
            && self.environment_id == context.environment_id
            && self.action_fingerprint == prepared.fingerprint(context)
            && self.expires_at_ms.is_none_or(|expiry| now_ms < expiry)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolExecutionContext {
    pub execution: ExecutionContext,
    pub authorization: AuthorizationRecord,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolOutcomeStatus {
    Succeeded,
    Failed,
    Denied,
    Cancelled,
    Unknown,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolOutcome {
    pub status: ToolOutcomeStatus,
    pub result: ToolResult,
}
impl ToolOutcome {
    pub fn from_result(result: ToolResult) -> Self {
        let status = if result.is_error {
            ToolOutcomeStatus::Failed
        } else {
            ToolOutcomeStatus::Succeeded
        };
        Self { status, result }
    }
    pub fn denied(call: &ToolCall, message: impl Into<String>) -> Self {
        Self {
            status: ToolOutcomeStatus::Denied,
            result: ToolResult::failure(call, message),
        }
    }
}

/// The exact action currently awaiting trusted host review. Text inside arguments is not authority.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PendingToolAction {
    pub prepared: PreparedToolCall,
    pub execution: ExecutionContext,
    pub authorization: AuthorizationRecord,
}
