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
    fn definitions(&self) -> Vec<ToolDefinition> {
        self.catalog().into_iter().map(|t| t.definition).collect()
    }
    fn catalog(&self) -> Vec<ToolDescriptor>;
    fn snapshot(&self, names: Option<&[String]>) -> Result<ActiveToolSet, ModelError>;
    fn prepare(
        &self,
        call: &ToolCall,
        active: &ActiveToolSet,
    ) -> Result<PreparedToolCall, ToolResult>;
    fn execute<'a>(
        &'a self,
        call: &'a PreparedToolCall,
        context: &'a ToolExecutionContext,
        cancellation: &'a CancellationToken,
    ) -> ToolFuture<'a>;
    fn discover(&self, query: &str) -> Vec<ToolDescriptor> {
        let query = query.to_lowercase();
        self.catalog()
            .into_iter()
            .filter(|t| {
                t.definition.name.to_lowercase().contains(&query)
                    || t.definition.description.to_lowercase().contains(&query)
            })
            .collect()
    }
}
pub type ToolFuture<'a> = Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>>;
/// Trusted host executor boundary. Implementations must bind the exact registered
/// descriptor and enforce every requested capability at execution, not just probe availability.
pub trait ExecutionBoundary: Send + Sync {
    fn check(&self, action: &PreparedToolCall, context: &ExecutionContext) -> Result<(), String>;
}
pub trait PermissionPolicy: Send + Sync {
    fn authorize(&self, call: &PreparedToolCall, context: &ExecutionContext)
        -> AuthorizationRecord;
}

mod runtime;
pub use runtime::*;
pub mod store;
pub use store::*;
pub mod context;
pub mod events;
pub use context::*;
pub use events::*;
