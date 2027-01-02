//! The photos that wait for a caption, and what a computer that holds the claim of
//! `library.claim_caption` may say about its photo. `sql/compact/captions.sql` has the rules of
//! claims and of saving. Nothing here touches a file, a place or a post of the photo.
use crate::captions::owner_captions::alone;
use muselens_core::{
    Error, Result,
    captions::training::Outcome,
    contracts::captions::{CaptionClaimWish, CaptionEnd, CaptionOffer},
    photos::media::ByteIdentity,
    services::web_views::{CaptionWork, KeptPhoto},
};
use sqlx::{PgPool, Row, postgres::PgRow};
use uuid::Uuid;

/// The photos of `archive` that wait for a caption, with numbers below `before` and with their
/// places, newest first. `asked`: only those that the owner asked for.
pub async fn waiting(
    pool: &PgPool,
    computer: Uuid,
    archive: Uuid,
    before: i64,
    asked: bool,
) -> Result<Vec<(CaptionOffer, KeptPhoto)>> {
    sqlx::query(include_str!("../../sql/compact/caption_offers.sql"))
        .bind(before)
        .bind(archive)
        .bind(computer)
        .bind(asked)
        .fetch_all(pool)
        .await
        .map_err(crate::database_error)?
        .iter()
        .map(|row| offer(row).map_err(|_| Error::internal("The waiting photos are unreadable.")))
        .collect()
}
fn offer(row: &PgRow) -> std::result::Result<(CaptionOffer, KeptPhoto), sqlx::Error> {
    let size: i64 = row.try_get("byte_size")?;
    let identity = ByteIdentity {
        byte_size: u64::try_from(size).map_err(|error| sqlx::Error::Decode(error.into()))?,
        sha256: row.try_get("sha256")?,
        sha512: row.try_get("sha512")?,
        blake3: row.try_get("blake3")?,
    };
    let folders: Vec<String> = row.try_get("folders")?;
    let names: Vec<String> = row.try_get("names")?;
    let offer = CaptionOffer {
        photo: row.try_get("id")?,
        identity: identity.clone(),
        person_checked: row.try_get("person_checked")?,
        request: row.try_get("request")?,
        captioned: row.try_get("captioned")?,
    };
    let places = folders.into_iter().zip(names).collect();
    Ok((offer, KeptPhoto { identity, places }))
}

#[derive(Clone, Copy, Debug)]
pub struct CaptionClaim {
    pub photo: i64,
    pub client: Uuid,
    pub ticket: Uuid,
}
impl CaptionClaim {
    /// Claims a photo for a model. `None`: another computer has it, or it gets no caption.
    pub async fn take(
        pool: &PgPool,
        client: Uuid,
        photo: i64,
        writer: &CaptionClaimWish,
    ) -> Result<Option<Self>> {
        let ticket: Option<Uuid> =
            sqlx::query_scalar("SELECT library.claim_caption($1,$2,$3,$4,$5)")
                .bind(photo)
                .bind(client)
                .bind(&writer.provider)
                .bind(&writer.model)
                .bind(&writer.recipe)
                .fetch_one(pool)
                .await
                .map_err(crate::rule_error)?;
        Ok(ticket.map(|ticket| Self {
            photo,
            client,
            ticket,
        }))
    }

    /// Every outcome ends the claim, so a photo never waits for a lease that nobody uses.
    pub async fn settle(self, pool: &PgPool, outcome: Option<&Outcome>) -> Result<CaptionEnd> {
        Ok(match outcome.filter(|outcome| outcome.plain()) {
            Some(Outcome::Caption(text)) if self.complete(pool, text).await?.is_some() => {
                CaptionEnd::Saved
            }
            Some(Outcome::NoPerson {
                policy_sha256,
                confidence,
            }) if self.no_person(pool, policy_sha256, *confidence).await? => CaptionEnd::Noted,
            Some(Outcome::Refused { reason }) => {
                self.release(pool, reason).await?;
                CaptionEnd::Rejected
            }
            Some(_) => CaptionEnd::Rejected,
            None => {
                self.release(pool, "invalid_answer").await?;
                CaptionEnd::Rejected
            }
        })
    }

    /// The saved caption, or `None` when the claim had ended or the photo is gone.
    pub async fn complete(self, pool: &PgPool, text: &str) -> Result<Option<i64>> {
        sqlx::query_scalar("SELECT library.complete_caption($1,$2,$3,$4)")
            .bind(self.photo)
            .bind(self.client)
            .bind(self.ticket)
            .bind(text)
            .fetch_one(pool)
            .await
            .map_err(crate::rule_error)
    }

    /// The person check found nobody, so the photo gets no caption by itself. It stays where
    /// it is and is shown as before, and the owner can still ask for a caption. False: the
    /// claim had ended, or the owner had asked for the caption meanwhile. Said again it is
    /// true again.
    pub async fn no_person(
        self,
        pool: &PgPool,
        policy_sha256: &str,
        confidence: Option<f64>,
    ) -> Result<bool> {
        let mut change = alone(pool, self.photo).await?;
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
        .map_err(crate::rule_error)?
        .rows_affected()
            == 1;
        if !ended {
            let said: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM library.processing_tasks WHERE kind='caption' AND file_id=$1
                  AND client_id=$2 AND attempt=$3 AND state='cancelled' AND error_type='no_person')",
            )
            .bind(self.photo)
            .bind(self.client)
            .bind(self.ticket)
            .fetch_one(&mut *change)
            .await
            .map_err(crate::rule_error)?;
            if said {
                return Ok(true);
            }
            change.rollback().await.map_err(crate::rule_error)?;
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
        .map_err(crate::rule_error)?;
        change.commit().await.map_err(crate::rule_error)?;
        Ok(true)
    }

    /// No caption came of it. The photo waits again, for any computer, and the reason stays
    /// with the job. A request of the owner stays a request.
    pub async fn release(self, pool: &PgPool, reason: &str) -> Result<bool> {
        let mut change = alone(pool, self.photo).await?;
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
        .map_err(crate::rule_error)?
        .rows_affected()
            == 1;
        change.commit().await.map_err(crate::rule_error)?;
        Ok(released)
    }
}

#[derive(Clone)]
pub struct CaptionRepository {
    pool: PgPool,
}
impl CaptionRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl CaptionWork for CaptionRepository {
    async fn waiting(
        &self,
        computer: Uuid,
        archive: Uuid,
        before: i64,
        asked: bool,
    ) -> Result<Vec<CaptionOffer>> {
        // Without it, an archive that is away would look as if nothing waited.
        crate::base::reading::archive_is_there(&self.pool, archive).await?;
        let photos = waiting(&self.pool, computer, archive, before, asked).await?;
        Ok(photos.into_iter().map(|(offer, _)| offer).collect())
    }
    async fn claim(
        &self,
        computer: Uuid,
        photo: i64,
        writer: &CaptionClaimWish,
    ) -> Result<Option<Uuid>> {
        let claim = CaptionClaim::take(&self.pool, computer, photo, writer).await?;
        Ok(claim.map(|claim| claim.ticket))
    }
    async fn finish(
        &self,
        computer: Uuid,
        photo: i64,
        ticket: Uuid,
        outcome: &Outcome,
    ) -> Result<CaptionEnd> {
        let claim = CaptionClaim {
            photo,
            client: computer,
            ticket,
        };
        let ended = claim.settle(&self.pool, Some(outcome)).await?;
        // The caption is safe already, so a job that cannot be read is only left out of the line.
        let jobs = crate::base::log_names::photo_jobs(&self.pool, &[photo]).await;
        let job = jobs.ok().and_then(|jobs| jobs.get(&photo).copied());
        tracing::info!(event="caption_ended",trace_id=job.map(tracing::field::display),photo,computer_id=%computer,
            outcome=ended.as_str(),"A computer is done with the caption of a photo");
        Ok(ended)
    }
}
