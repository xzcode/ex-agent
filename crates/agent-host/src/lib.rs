//! Trusted host configuration and adapter composition shared by CLI, SDK and service.
pub mod application;
pub mod config;
pub use application::{Application, SetupOptions};
pub use config::Config;
