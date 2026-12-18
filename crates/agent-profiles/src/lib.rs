//! Host-selected profiles, quoted workspace references and independently verified artifacts.
//!
//! Profiles configure the existing Runtime. Files never become permission grants,
//! and a model's final message is not sufficient proof of a task's acceptance.
mod office;
mod profile;
mod verify;

pub use office::*;
pub use profile::*;
pub use verify::*;
