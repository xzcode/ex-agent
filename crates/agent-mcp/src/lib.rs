//! Raw MCP 2025-11-25 client. Server metadata is data, never authority.
mod client;
mod config;
mod error;
mod http;
mod stdio;
mod tools;
mod wire;
pub use client::*;
pub use config::*;
pub use error::*;
pub use tools::McpRegistration;
