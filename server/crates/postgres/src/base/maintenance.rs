//! The owner's word that all work stands still, in one row of the settings. It outlasts every
//! restart, and the server, its worker, the updater and the backup all read it here.
use async_trait::async_trait;
use muselens_core::{
    Error, Result,
    contracts::maintenance::{Maintenance, Standstill, WorkLeft},
    services::web_views::MaintenanceDesk,
};
use serde_json::Value;
use sqlx::{PgExecutor, PgPool, Row};

const STANDSTILL: &str = "SELECT document FROM library.settings WHERE category='maintenance' AND name='standstill' AND active";
/// Stopping again keeps the time of the first stop, and takes back a wish to start.
const STOP: &str = "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,activated_at,activated_by,active)
 VALUES('maintenance','standstill',1,1,jsonb_build_object('since',floor(extract(epoch FROM clock_timestamp()))::bigint,'start',false),$1,clock_timestamp(),clock_timestamp(),$1,true)
 ON CONFLICT(category,name,revision_no) DO UPDATE SET
 document=CASE WHEN settings.document='null'::jsonb THEN EXCLUDED.document ELSE settings.document||'{\"start\":false}' END,
 activated_at=EXCLUDED.activated_at,activated_by=EXCLUDED.activated_by";
const START: &str = "UPDATE library.settings SET document=document||'{\"start\":true}',activated_at=clock_timestamp(),activated_by=$1
 WHERE category='maintenance' AND name='standstill' AND active AND document<>'null'::jsonb";
/// Only what the owner still wants: a stop that came meanwhile stays.
const OVER: &str = "UPDATE library.settings SET document='null'::jsonb
 WHERE category='maintenance' AND name='standstill' AND active AND document->'start'='true'::jsonb";

/// What has begun and has not ended. A lease that ran out holds nothing up.
pub const RUNNING: &str = "SELECT
 (SELECT count(*) FROM library.processing_tasks WHERE kind='caption' AND state='leased' AND lease_expires_at>transaction_timestamp()) AS captions,
 (SELECT count(*) FROM library.job_runs WHERE state IN ('leased','running') AND lease_expires_at>transaction_timestamp()) AS client_leases,
 (SELECT count(*) FROM library.processing_tasks WHERE (kind='publish' AND state IN ('queued','leased','processing','publishing','retry_wait')) OR (kind='move' AND state='processing') OR (kind IN ('archive_scan','dedupe') AND state='processing' AND lease_expires_at>transaction_timestamp())) AS publication_tasks,
 (SELECT count(*) FROM library.processing_tasks WHERE kind='verify' AND state IN ('queued','processing','retry_wait')) AS verification_tasks,
 (SELECT count(*) FROM library.processing_tasks upload JOIN library.job_runs run ON run.id=upload.run_id WHERE upload.kind='upload' AND upload.state='uploading' AND run.state IN ('leased','running') AND run.lease_expires_at>transaction_timestamp()) AS active_uploads";

/// Photos in the queue that nobody can store now, because the archive is away. They are safe, and
/// the work on them goes on after the standstill.
const WAITING: &str = "SELECT count(*) FROM library.processing_tasks WHERE ((kind IN ('publish','verify') AND state IN ('queued','retry_wait'))
 OR (kind='move' AND state='processing' AND lease_expires_at<=transaction_timestamp()))
 AND NOT EXISTS(SELECT FROM library.storage_roots WHERE enabled AND verification_status='healthy')";

pub async fn standstill(from: impl PgExecutor<'_>) -> Result<Option<Standstill>> {
    let document: Option<Value> = sqlx::query_scalar(STANDSTILL)
        .fetch_optional(from)
        .await
        .map_err(crate::database_error)?;
    serde_json::from_value(document.unwrap_or(Value::Null))
        .map_err(|_| Error::conflict("The stored standstill is invalid."))
}

#[derive(Clone)]
pub struct MaintenanceRepository {
    pool: PgPool,
}
impl MaintenanceRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    async fn left(&self) -> Result<WorkLeft> {
        let row = sqlx::query(RUNNING)
            .fetch_one(&self.pool)
            .await
            .map_err(crate::database_error)?;
        let waiting: i64 = sqlx::query_scalar(WAITING)
            .fetch_one(&self.pool)
            .await
            .map_err(crate::database_error)?;
        let count = |name: &str| row.try_get::<i64, _>(name).map_err(crate::database_error);
        Ok(WorkLeft {
            computers: count("client_leases")?,
            photos: (count("publication_tasks")?
                + count("verification_tasks")?
                + count("active_uploads")?
                - waiting)
                .max(0),
            captions: count("captions")?,
        })
    }
    /// The archive can be written, so the work goes on. False: the owner stopped it again.
    pub async fn over(&self) -> Result<bool> {
        let done = sqlx::query(OVER)
            .execute(&self.pool)
            .await
            .map_err(crate::database_error)?;
        Ok(done.rows_affected() > 0)
    }
}
#[async_trait]
impl MaintenanceDesk for MaintenanceRepository {
    async fn standstill(&self) -> Result<Option<Standstill>> {
        standstill(&self.pool).await
    }
    async fn maintenance(&self) -> Result<Maintenance> {
        // Read after the word, because work that began before it is still there.
        let standstill = standstill(&self.pool).await?;
        Ok(Maintenance::new(standstill, self.left().await?))
    }
    async fn stop(&self, actor: &str) -> Result<()> {
        sqlx::query(STOP)
            .bind(actor)
            .execute(&self.pool)
            .await
            .map_err(crate::database_error)?;
        tracing::info!(
            event = "maintenance_began",
            stage = "maintenance",
            "The owner stops all work"
        );
        Ok(())
    }
    async fn start(&self, actor: &str) -> Result<()> {
        sqlx::query(START)
            .bind(actor)
            .execute(&self.pool)
            .await
            .map_err(crate::database_error)?;
        tracing::info!(
            event = "maintenance_ends",
            stage = "maintenance",
            "The owner starts the work again, once the archive can be written"
        );
        Ok(())
    }
}
