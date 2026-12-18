//! Descriptor-confined workspace IO and actual Linux namespace process isolation.
use std::fmt;
mod workspace;
pub use workspace::*;
mod process;
pub use process::*;
mod tools;
pub use tools::*;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalError {
    NotFound,
    Denied(String),
    Invalid(String),
    Io(String),
    Unknown(String),
    Unavailable(String),
}
impl LocalError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound)
    }
    pub fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown(_))
    }
    pub(crate) fn from_io(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::NotFound => Self::NotFound,
            std::io::ErrorKind::PermissionDenied => {
                Self::Denied("filesystem or execution access denied".into())
            }
            _ => Self::Io("filesystem or execution operation failed".into()),
        }
    }
}
impl fmt::Display for LocalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "workspace item not found"),
            Self::Denied(s)
            | Self::Invalid(s)
            | Self::Io(s)
            | Self::Unknown(s)
            | Self::Unavailable(s) => f.write_str(s),
        }
    }
}
impl std::error::Error for LocalError {}
