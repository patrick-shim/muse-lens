//! Why caption work could not continue.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    InvalidSettings,
    ConsentRequired,
    Storage,
    Incompatible,
    InvalidCaption(&'static str),
    TemporarilyUnavailable,
    /// The service never took the photo, so nothing was written and nothing is paid.
    NotSent,
    NotAuthorized,
    Cancelled,
}
pub type Result<T> = std::result::Result<T, Failure>;
#[cfg(feature = "sqlite")]
impl From<rusqlite::Error> for Failure {
    fn from(_: rusqlite::Error) -> Self {
        Self::Storage
    }
}
