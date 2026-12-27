//! What a computer that holds the claim of `library.claim_caption` may say about its photo.
//! `sql/compact/captions.sql` has the rules of claims and of saving. Nothing here touches a file,
//! a place or a post of the photo.
use scrapper_core::Result;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

#[derive(Clone, Copy, Debug)]
pub struct CaptionClaim {
    pub photo: i64,
    pub client: Uuid,
    pub ticket: Uuid,
}
impl CaptionClaim {
    /// The saved caption, or `None` when the claim had ended or the photo is gone.
    pub async fn complete(self, pool: &PgPool, text: &str) -> Result<Option<i64>> {
        sqlx::query_scalar("SELECT library.complete_caption($1,$2,$3,$4)")
            .bind(self.photo)
            .bind(self.client)
            .bind(self.ticket)
            .bind(text)
            .fetch_one(pool)
            .await
            .map_err(super::rule_error)
    }

    /// The person check found nobody, so the photo gets no caption by itself. It stays where
    /// it is and is shown as before, and the owner can still ask for a caption. False: the
    /// claim had ended, or the owner had asked for the caption meanwhile.
    pub async fn no_person(
        self,
        pool: &PgPool,
        policy_sha256: &str,
        confidence: Option<f64>,
    ) -> Result<bool> {
        let mut change = self.begin(pool).await?;
        let ended = sqlx::query(
            "UPDATE library.processing_tasks SET state='cancelled',error_type='no_person',finished_at=clock_timestamp()
              WHERE kind='caption' AND file_id=$1 AND client_id=$2 AND attempt=$3 AND state='leased'
                AND lease_expires_at>clock_timestamp() AND requested_by IS NULL",
        )
        .bind(self.photo)
        .bind(self.client)
        .bind(self.ticket)
        .execute(&mut *change)
        .await
        .map_err(super::rule_error)?
        .rows_affected()
            == 1;
        if !ended {
            change.rollback().await.map_err(super::rule_error)?;
            self.release(pool, "no_person").await?;
            return Ok(false);
        }
        // An answer that is there already came from the app that took the photo.
        sqlx::query(
            "UPDATE library.photos SET person_result='no_human',person_confidence=$2,person_policy=$3,
                person_checked_at=clock_timestamp() WHERE id=$1 AND person_result IS NULL",
        )
        .bind(self.photo)
        .bind(confidence)
        .bind(policy_sha256)
        .execute(&mut *change)
        .await
        .map_err(super::rule_error)?;
        change.commit().await.map_err(super::rule_error)?;
        Ok(true)
    }

    /// No caption came of it. The photo waits again, for any computer, and the reason stays
    /// with the job. A request of the owner stays a request.
    pub async fn release(self, pool: &PgPool, reason: &str) -> Result<bool> {
        let mut change = self.begin(pool).await?;
        let released = sqlx::query(
            "UPDATE library.processing_tasks SET state='waiting',error_type=$4,attempt_number=coalesce(attempt_number,0)+1
              WHERE kind='caption' AND file_id=$1 AND client_id=$2 AND attempt=$3 AND state='leased'",
        )
        .bind(self.photo)
        .bind(self.client)
        .bind(self.ticket)
        .bind(reason)
        .execute(&mut *change)
        .await
        .map_err(super::rule_error)?
        .rows_affected()
            == 1;
        change.commit().await.map_err(super::rule_error)?;
        Ok(released)
    }

    /// Whoever writes takes the caption lock of the photo first.
    async fn begin(self, pool: &PgPool) -> Result<Transaction<'static, Postgres>> {
        let mut change = pool.begin().await.map_err(super::rule_error)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('caption/'||$1::text,2))")
            .bind(self.photo)
            .execute(&mut *change)
            .await
            .map_err(super::rule_error)?;
        Ok(change)
    }
}
