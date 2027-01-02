//! What the database knows about the parts of the server: the archive and the captions.
use chrono::{DateTime, Utc};
use muselens_core::{Error, Result};
use sqlx::{PgPool, Row};

/// The photos that `caption_offers.sql` hands out, of every folder. Few of a grown library have
/// no caption, so they come first and the places are looked up for each of them alone. As a join
/// PostgreSQL may read every place there is, and without `MATERIALIZED` it expects to look for
/// every photo and compiles the statement, which takes longer than the answer.
pub(crate) const WITHOUT_CAPTION: &str =
    "(WITH none AS MATERIALIZED (SELECT id FROM library.photos WHERE current_caption_id IS NULL
        AND (person_result IS NULL OR person_result IN ('human','uncertain'))
        AND hash_completeness='complete_triple_hash') SELECT id FROM none) m
      WHERE coalesce((SELECT true FROM library.photo_locations i WHERE i.file_id=m.id
        AND i.state IN ('retained','conflicting') AND i.absent_at IS NULL AND i.deleted_at IS NULL
        AND i.verified_at IS NOT NULL LIMIT 1),false)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PartFacts {
    /// The owner has chosen where photos are saved.
    pub has_archive: bool,
    /// When the program that saves photos last found the archive well. `None`: never yet.
    pub archive: Option<DateTime<Utc>>,
    /// Photos that no computer has tried in vain and that have no caption.
    pub captions_waiting: u64,
    /// Since when the one of them waits that came first.
    pub captions_since: Option<DateTime<Utc>>,
    /// When the last caption was written.
    pub captioned: Option<DateTime<Utc>>,
    /// A computer holds a photo for a caption.
    pub captioning: bool,
}

#[derive(Clone)]
pub struct PartFactsRepository {
    pool: PgPool,
}
impl PartFactsRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    pub async fn read(&self) -> Result<PartFacts> {
        // Those that only failed so far are left out.
        let row = sqlx::query(&format!(
            "SELECT EXISTS(SELECT FROM library.storage_roots WHERE enabled) AS has_archive,
             (SELECT CASE WHEN bool_and(last_verified_at IS NOT NULL) THEN min(last_verified_at) END
              FROM library.storage_roots WHERE enabled) AS archive,
             coalesce(waits.photos,0) AS waiting,waits.since,
             (SELECT max(created_at) FROM library.captions WHERE origin='model') AS captioned,
             EXISTS(SELECT FROM library.processing_tasks WHERE kind='caption' AND state='leased'
               AND lease_expires_at>statement_timestamp()) AS captioning
             -- A photo from before its time was written down has waited long enough.
             FROM (SELECT count(*) AS photos,min(coalesce((SELECT p.added_at FROM library.photos p WHERE p.id=m.id),'epoch')) AS since
              FROM {WITHOUT_CAPTION}
                AND NOT coalesce((SELECT true FROM library.processing_tasks t WHERE t.file_id=m.id AND t.kind='caption'
                  AND t.state='waiting' AND t.error_type IS NOT NULL LIMIT 1),false)) waits"
        ))
        .fetch_one(&self.pool)
        .await
        .map_err(crate::database_error)?;
        Ok(PartFacts {
            has_archive: row.get("has_archive"),
            archive: row.get("archive"),
            captions_waiting: u64::try_from(row.get::<i64, _>("waiting"))
                .map_err(|_| Error::conflict("Stored caption counts are invalid."))?,
            captions_since: row.get("since"),
            captioned: row.get("captioned"),
            captioning: row.get("captioning"),
        })
    }
}
