//! Worker capabilities and enabled archive registrations.
use super::queries;
use crate::{
    base::life::{self, Life, Standing},
    database_error,
};
use muselens_core::{Error, Result};
use serde_json::json;
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct WorkerRegistry {
    pool: PgPool,
    name: String,
    version: String,
}
/// Held as long as this worker lives. The database lets go of it when the connection ends, so
/// nobody else holds it only when no other process works under this name.
pub struct Presence {
    _held: PgConnection,
}
#[derive(Debug, Clone)]
pub struct ArchiveRegistration {
    pub storage_location_key: String,
    pub archive_uuid: Uuid,
    pub verification_status: String,
}
/// Why the archive cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Away {
    Unverified,
    /// It names another server, which stores its photos there.
    OfAnother,
}
impl Away {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unverified => "Archive verification failed.",
            Self::OfAnother => "Another server stores its photos here.",
        }
    }
}
impl WorkerRegistry {
    pub fn new(pool: PgPool, name: String, version: String) -> Self {
        Self {
            pool,
            name,
            version,
        }
    }
    pub async fn register(&self) -> Result<Uuid> {
        let row=sqlx::query(queries::REGISTRY_REGISTER_WORKER).bind(Uuid::new_v4()).bind(&self.name).bind(&self.version)
            .bind(json!({"byte_verification":["sha256","sha512","blake3"],"image_decoding":true,"archive_publication":true,"archive_verification":true}))
            .fetch_one(&self.pool).await.map_err(database_error)?;
        row.try_get("id").map_err(database_error)
    }
    /// Without another living process of this name, what a former one was doing when it was cut
    /// off is free at once, and not only after its lease. `None` while another one lives, or
    /// while the database did not notice yet that it is gone: then the lease decides as before.
    pub async fn take_over(&self, worker: Uuid) -> Result<Option<(Presence, u64)>> {
        let mut held = self.pool.acquire().await.map_err(database_error)?.detach();
        // The computer of a server can lose its power while the one of the database goes on.
        for setting in [
            "SET tcp_keepalives_idle = 15",
            "SET tcp_keepalives_interval = 5",
            "SET tcp_keepalives_count = 3",
        ] {
            sqlx::query(setting)
                .execute(&mut held)
                .await
                .map_err(database_error)?;
        }
        let alone: bool =
            sqlx::query_scalar("SELECT pg_try_advisory_lock(hashtextextended('worker/'||$1,0))")
                .bind(&self.name)
                .fetch_one(&mut held)
                .await
                .map_err(database_error)?;
        if !alone {
            return Ok(None);
        }
        let freed = sqlx::query(queries::REGISTRY_LET_GO)
            .bind(worker)
            .execute(&mut held)
            .await
            .map_err(database_error)?
            .rows_affected();
        Ok(Some((Presence { _held: held }, freed)))
    }
    pub async fn archive_registration(&self, id: Uuid) -> Result<ArchiveRegistration> {
        let rows = sqlx::query(queries::REGISTRY_ENABLED_ARCHIVE)
            .bind(id)
            .fetch_all(&self.pool)
            .await
            .map_err(database_error)?;
        if rows.len() != 1 {
            return Err(Error::conflict(
                "Worker archive must match exactly one enabled registration.",
            ));
        }
        Ok(ArchiveRegistration {
            storage_location_key: rows[0]
                .try_get("storage_location_key")
                .map_err(database_error)?,
            archive_uuid: rows[0].try_get("archive_uuid").map_err(database_error)?,
            verification_status: rows[0]
                .try_get("verification_status")
                .map_err(database_error)?,
        })
    }
    /// Says that the archive can be used, when this server is the one that stores there. `owner`
    /// is whom the archive names. With [`Standing::Claims`] nothing was said yet: the archive has
    /// to name this life first.
    pub async fn admit_archive(&self, id: Uuid, owner: Option<Uuid>) -> Result<(Life, Standing)> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        let rows = sqlx::query(queries::REGISTRY_LOCK_ARCHIVE)
            .bind(id)
            .fetch_all(transaction.as_mut())
            .await
            .map_err(database_error)?;
        if rows.len() != 1 {
            return Err(Error::conflict(
                "Worker archive must match exactly one enabled registration.",
            ));
        }
        let key: String = rows[0]
            .try_get("storage_location_key")
            .map_err(database_error)?;
        let life = life::life(&mut transaction, &self.name).await?;
        let standing = life.standing(owner);
        if standing == Standing::Stores {
            if life.claims {
                life::claims(&mut transaction, false, &self.name).await?;
            }
            sqlx::query(queries::REGISTRY_SET_ARCHIVE_HEALTHY)
                .bind(&key)
                .execute(transaction.as_mut())
                .await
                .map_err(database_error)?;
        }
        transaction.commit().await.map_err(database_error)?;
        Ok((life, standing))
    }
    pub async fn mark_archive_unavailable(&self, id: Uuid, why: Away) -> Result<()> {
        sqlx::query(queries::REGISTRY_SET_ARCHIVE_UNAVAILABLE)
            .bind(why.as_str())
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(database_error)?;
        Ok(())
    }
}
