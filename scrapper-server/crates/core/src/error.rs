//! Bounded public failures. Underlying database/IO errors never become user text.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Invalid,
    Unauthorized,
    NotFound,
    Conflict,
    Unavailable,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct Error {
    pub kind: ErrorKind,
    pub code: String,
    pub message: String,
}
pub type Result<T> = std::result::Result<T, Error>;
impl Error {
    pub fn new(kind: ErrorKind, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind,
            code: code.into(),
            message: message.into(),
        }
    }
    pub fn invalid(message: &str) -> Self {
        Self::new(ErrorKind::Invalid, "invalid_request", message)
    }
    pub fn conflict(message: &str) -> Self {
        Self::new(ErrorKind::Conflict, "conflict", message)
    }
    pub fn unauthorized(message: &str) -> Self {
        Self::new(ErrorKind::Unauthorized, "invalid_agent_credential", message)
    }
    pub fn not_found(message: &str) -> Self {
        Self::new(ErrorKind::NotFound, "not_found", message)
    }
    pub fn unavailable(message: &str) -> Self {
        Self::new(ErrorKind::Unavailable, "service_unavailable", message)
    }
    pub fn internal(message: &str) -> Self {
        Self::new(ErrorKind::Internal, "internal_error", message)
    }
    pub fn lease(code: &str, message: &str) -> Self {
        Self::new(ErrorKind::Conflict, code, message)
    }
}
