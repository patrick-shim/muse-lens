//! Connection requests of new computers. The rules are in `sql/compact/connections.sql`.
use scrapper_core::{Error, Result, connecting::shown_name};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionAnswer {
    Waiting,
    Accepted,
    Declined,
    Expired,
    /// Five others wait.
    Full,
    /// The request ID or the key belongs to something else, or the access ended.
    Refused,
}
impl ConnectionAnswer {
    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "waiting" => Self::Waiting,
            "accepted" => Self::Accepted,
            "declined" => Self::Declined,
            "expired" => Self::Expired,
            "full" => Self::Full,
            "refused" => Self::Refused,
            _ => return Err(Error::conflict("Stored connection data is invalid.")),
        })
    }
}
/// What a computer says about itself. Nothing of it is proven.
#[derive(Clone, Debug)]
pub struct ComputerFacts<'a> {
    pub name: &'a str,
    pub os: &'a str,
    pub app_version: &'a str,
    pub protocol_version: i32,
    pub capabilities: &'a Value,
}

#[derive(Clone)]
pub struct ConnectionRequests {
    pool: PgPool,
}
impl ConnectionRequests {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    /// Asking again with the same ID and key changes nothing.
    pub async fn ask(
        &self,
        request: Uuid,
        key_sha256: &[u8; 32],
        computer: &ComputerFacts<'_>,
    ) -> Result<ConnectionAnswer> {
        let answer: String =
            sqlx::query_scalar("SELECT library.request_connection($1,$2,$3,$4,$5,$6,$7)")
                .bind(request)
                .bind(key_sha256.as_slice())
                .bind(shown_name(computer.name))
                .bind(shown_name(computer.os))
                .bind(shown_name(computer.app_version))
                .bind(computer.protocol_version)
                .bind(computer.capabilities)
                .fetch_one(&self.pool)
                .await
                .map_err(super::rule_error)?;
        ConnectionAnswer::parse(&answer)
    }
    pub async fn state(&self, request: Uuid, key_sha256: &[u8; 32]) -> Result<ConnectionAnswer> {
        let answer: String = sqlx::query_scalar("SELECT library.connection_state($1,$2)")
            .bind(request)
            .bind(key_sha256.as_slice())
            .fetch_one(&self.pool)
            .await
            .map_err(super::rule_error)?;
        ConnectionAnswer::parse(&answer)
    }
    /// Returns the computer. `same`: it is that known computer, whose old key ends. `None`:
    /// the request ended before.
    pub async fn accept(&self, request: Uuid, same: Option<Uuid>) -> Result<Option<Uuid>> {
        sqlx::query_scalar("SELECT library.accept_connection($1,$2)")
            .bind(request)
            .bind(same)
            .fetch_one(&self.pool)
            .await
            .map_err(super::rule_error)
    }
    /// False when the request ended in another way before.
    pub async fn decline(&self, request: Uuid) -> Result<bool> {
        sqlx::query_scalar("SELECT library.decline_connection($1)")
            .bind(request)
            .fetch_one(&self.pool)
            .await
            .map_err(super::rule_error)
    }
}
