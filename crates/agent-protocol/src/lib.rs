//! Provider-neutral semantic protocol. Opaque replay belongs to its exact scope.
use serde::{Deserialize, Serialize};
use serde_json::Value;
mod execution;
pub use execution::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Mock,
    #[serde(rename = "openai_responses")]
    OpenAiResponses,
    Anthropic,
    ChatCompletions,
    Gemini,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider: ProviderKind,
    pub connection: String,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayScope {
    pub provider: ProviderKind,
    pub connection: String,
    pub model: String,
    pub session_id: String,
    pub protocol_version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderReplay {
    pub scope: ReplayScope,
    pub payload: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    pub call_id: String,
    pub name: String,
    pub is_error: bool,
    pub output: Value,
}
impl ToolResult {
    pub fn failure(call: &ToolCall, message: impl Into<String>) -> Self {
        Self {
            call_id: call.id.clone(),
            name: call.name.clone(),
            is_error: true,
            output: serde_json::json!({"error": message.into()}),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    FinalAnswer,
    ToolCalls,
    OutputLimit,
    Refused,
    Incomplete,
    Cancelled,
    ProviderOther(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageSource {
    #[default]
    Unknown,
    Reported,
    Estimated,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
    pub cached_input_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub source: UsageSource,
}
impl Usage {
    /// Detail counters are subsets, never additional billable tokens.
    pub fn total(&self) -> Option<u64> {
        self.total_tokens
            .or_else(|| self.input_tokens?.checked_add(self.output_tokens?))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelTurn {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub stop_reason: StopReason,
    pub usage: Usage,
    pub replay: Option<ProviderReplay>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConversationItem {
    User { text: String },
    Assistant { turn: Box<ModelTurn> },
    ToolResult { result: ToolResult },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenerationOptions {
    pub max_output_tokens: Option<u64>,
    pub parallel_tool_calls: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelRequest {
    pub model: ModelRef,
    pub session_id: String,
    pub instructions: Option<String>,
    pub history: Vec<ConversationItem>,
    pub tools: Vec<ToolDefinition>,
    pub options: GenerationOptions,
}
impl ModelRequest {
    pub fn replay_scope(&self, protocol_version: &str) -> ReplayScope {
        ReplayScope {
            provider: self.model.provider,
            connection: self.model.connection.clone(),
            model: self.model.model.clone(),
            session_id: self.session_id.clone(),
            protocol_version: protocol_version.into(),
        }
    }
    pub fn validate_replay(
        &self,
        replay: &ProviderReplay,
        protocol_version: &str,
    ) -> Result<(), ModelError> {
        if replay.scope != self.replay_scope(protocol_version) {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "provider replay scope mismatch",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCapabilities {
    pub streaming: bool,
    pub tools: bool,
    pub parallel_tool_calls: bool,
    pub max_output_tokens: Option<u64>,
}
impl Default for ProviderCapabilities {
    fn default() -> Self {
        Self {
            streaming: true,
            tools: true,
            parallel_tool_calls: false,
            max_output_tokens: None,
        }
    }
}
impl ProviderCapabilities {
    pub fn validate(&self, request: &ModelRequest) -> Result<(), ModelError> {
        if self.max_output_tokens == Some(0) {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "configured model output capability must be positive",
            ));
        }
        if !self.streaming
            || (!self.tools && !request.tools.is_empty())
            || (request.options.parallel_tool_calls && !self.parallel_tool_calls)
        {
            return Err(ModelError::new(
                ErrorKind::Unsupported,
                "requested capability is not supported",
            ));
        }
        if let (Some(wanted), Some(limit)) =
            (request.options.max_output_tokens, self.max_output_tokens)
        {
            if wanted > limit {
                return Err(ModelError::new(
                    ErrorKind::Unsupported,
                    "output limit exceeds configured model capability",
                ));
            }
        }
        if request.options.max_output_tokens == Some(0) {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "output limit must be positive",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    InvalidRequest,
    Unsupported,
    Authentication,
    RateLimit,
    Transport,
    Protocol,
    Provider,
    Cancelled,
    Timeout,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelError {
    pub kind: ErrorKind,
    pub message: String,
    pub retryable: bool,
    pub retry_after_ms: Option<u64>,
    pub usage: Option<Box<Usage>>,
}
impl ModelError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            retryable: false,
            retry_after_ms: None,
            usage: None,
        }
    }
    pub fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "operation cancelled")
    }
}
impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}
impl std::error::Error for ModelError {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModelEvent {
    Started,
    TextDelta {
        item_id: String,
        part_index: u32,
        text: String,
    },
    ReasoningSummaryDelta {
        item_id: String,
        text: String,
    },
    ToolCallStarted {
        id: String,
        name: String,
    },
    ToolArgumentsDelta {
        id: String,
        chunk: String,
    },
    ToolCallReady {
        call: ToolCall,
    },
    UsageUpdated {
        usage: Usage,
    },
    Finished {
        reason: StopReason,
    },
}
