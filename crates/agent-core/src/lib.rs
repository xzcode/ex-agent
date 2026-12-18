//! Execution policy and ports; no vendor wire format, credentials or terminal IO.
use agent_protocol::*;
use std::{future::Future, pin::Pin};
pub use tokio_util::sync::CancellationToken;

pub type ModelFuture<'a> = Pin<Box<dyn Future<Output = Result<ModelTurn, ModelError>> + Send + 'a>>;
pub type ModelEventSink<'a> = dyn FnMut(ModelEvent) + Send + 'a;
pub trait ModelProvider: Send + Sync {
    fn capabilities(&self) -> ProviderCapabilities;
    fn generate<'a>(
        &'a self,
        request: &'a ModelRequest,
        cancellation: &'a CancellationToken,
        events: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a>;
}
pub trait ToolExecutor: Send + Sync {
    fn definitions(&self) -> Vec<ToolDefinition>;
    /// M11–M15 executors expose pure tools only. Side effects require later policy milestones.
    fn execute(&self, call: &ToolCall) -> ToolResult;
}

mod runtime;
pub use runtime::*;
