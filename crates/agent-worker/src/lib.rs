//! Authenticated, journaled execution workers. Remote tool transport is not an Agent Loop.
mod client;
mod journal;
mod local;
mod server;
mod wire;
pub use client::{RemoteConfig, RemoteWorker};
pub use local::{LocalWorker, WorkerConfig};
pub use server::WorkerServer;
pub use wire::{Artifact, WorkerDescription, WorkerRecord, WorkerState};

use agent_protocol::{ToolCall, ToolOutcome, ToolOutcomeStatus, ToolResult};
use std::time::{SystemTime, UNIX_EPOCH};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().try_into().unwrap_or(u64::MAX))
        .unwrap_or(u64::MAX)
}
fn unknown(call: &ToolCall, reason: &str) -> ToolOutcome {
    ToolOutcome {
        status: ToolOutcomeStatus::Unknown,
        result: ToolResult::failure(call, reason),
    }
}
fn cancelled(call: &ToolCall) -> ToolOutcome {
    ToolOutcome {
        status: ToolOutcomeStatus::Cancelled,
        result: ToolResult::failure(call, "worker request cancelled before dispatch"),
    }
}
