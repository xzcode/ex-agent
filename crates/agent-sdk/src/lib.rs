//! Public typed host SDK. Every task uses the existing `agent_core::Runtime`.
//! Durable request admission is separate from the runtime's execution journal:
//! an interrupted request is inspected or explicitly resumed, never resubmitted.
mod client;
mod engine;
mod ledger;
mod types;
pub use agent_core::{CancellationToken, RunReport, RuntimeEvent};
pub use client::*;
pub use engine::*;
pub use types::*;
/// Check a service host file before exposing any writable workspace.
pub fn require_service_config_path(
    path: &str,
    workspace: &std::path::Path,
) -> Result<(), ApiError> {
    agent_host::application::require_host_path(path, workspace, "service config")
        .map_err(ApiError::invalid)
}

/// Scoped child-agent scheduling for embedded hosts.
pub use agent_scheduler as scheduler;
