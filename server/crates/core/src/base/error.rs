//! Bounded public failures. Underlying database/IO errors never become user text.
use crate::base::misfit::Misfit;
use crate::base::refusals::Refusal;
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
    /// Why, when an app is refused.
    reason: Option<Refusal>,
    misfit: Option<Box<Misfit>>,
}
pub type Result<T> = std::result::Result<T, Error>;
impl Error {
    pub const DATABASE_AWAY: &str = "database_unavailable";
    pub fn new(kind: ErrorKind, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind,
            code: code.into(),
            message: message.into(),
            reason: None,
            misfit: None,
        }
    }
    /// A request of an app is refused. See [`crate::base::refusals`].
    pub fn refused(why: Refusal, message: &str) -> Self {
        Self::new(why.kind(), why.code(), message).because(why)
    }
    /// What was recorded before cannot be read. Only this profile or photo is lost to the app.
    pub fn broken(message: &str) -> Self {
        Self::refused(Refusal::RecordBroken, message)
    }
    /// Which part of a message breaks its contract.
    pub fn at_misfit(mut self, place: String, of_answer: bool) -> Self {
        self.misfit = Some(Box::new(Misfit { place, of_answer }));
        self
    }
    pub fn misfit(&self) -> Option<&Misfit> {
        self.misfit.as_deref()
    }
    pub fn because(mut self, why: Refusal) -> Self {
        self.reason = Some(why);
        self
    }
    /// An app that does not know this code reads another one. The reason stays.
    pub fn with_code(mut self, code: &str) -> Self {
        self.code = code.into();
        self
    }
    /// `None` when nobody said why.
    pub fn reason(&self) -> Option<Refusal> {
        self.reason.or_else(|| Refusal::of_code(&self.code))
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
    /// The database is busy or away, whatever it was asked for.
    pub fn database_away() -> Self {
        Self::new(
            ErrorKind::Unavailable,
            Self::DATABASE_AWAY,
            "The database operation could not be completed.",
        )
    }
    pub fn internal(message: &str) -> Self {
        Self::new(ErrorKind::Internal, "internal_error", message)
    }
    pub fn lease(code: &str, message: &str) -> Self {
        Self::new(ErrorKind::Conflict, code, message)
    }
}
