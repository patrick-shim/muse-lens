//! Role-specific readiness verifies the current immutable schema identity.
use muselens_core::{Result, control::Readiness};
use sqlx::PgPool;
#[derive(Clone)]
pub struct ReadinessRepository {
    pool: PgPool,
}
impl ReadinessRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl Readiness for ReadinessRepository {
    async fn ready(&self) -> Result<()> {
        super::schema::verify(&self.pool).await
    }
}
