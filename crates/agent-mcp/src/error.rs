use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpErrorKind {
    Configuration,
    Protocol,
    Transport,
    Timeout,
    Cancelled,
    Remote,
    SessionLost,
    Unsupported,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpError {
    pub kind: McpErrorKind,
    /// Fixed diagnostics; remote messages and credential values are never copied here.
    pub message: String,
    pub may_have_executed: bool,
    pub remote_code: Option<i64>,
}
impl McpError {
    pub fn new(kind: McpErrorKind, message: impl Into<String>, may_have_executed: bool) -> Self {
        Self {
            kind,
            message: message.into(),
            may_have_executed,
            remote_code: None,
        }
    }
}
impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}
impl std::error::Error for McpError {}
