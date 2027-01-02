//! What the connected apps show and set for the whole library.
use crate::archive::part_facts::WITHOUT_CAPTION;
use crate::{
    base::reading::{archive_is_there, count, midnight},
    collection::{pace, rota::COMPUTERS},
    profiles::configurations::ConfigurationRepository,
};
use muselens_core::{
    Error, Result,
    base::hours::Hours,
    contracts::web::{
        BeginsLater, CaptionCounts, ComputersNow, CountChange, Face, Faces, HoursState,
        PhotoChoice, PhotoChoiceChange, PhotoChoiceState, PhotoSample, SlowdownChange, SpeedChange,
        SpeedState,
    },
    photos::media::ByteIdentity,
    services::{
        control::Configurations,
        web_views::{KeptPhoto, LibraryOverview},
    },
    setup::{configuration::OWNER_UNCERTAIN_THRESHOLD, configuration::ValidatedConfiguration},
};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

/// A photo `m` with a copy `i` that the archive `$1` should hold, small enough to send.
const KEPT: &str = "library.photos m
 JOIN library.photo_locations i ON i.file_id=m.id
 JOIN library.storage_roots a ON a.location_key=i.storage_location_key
 WHERE a.archive_uuid=$1 AND a.enabled AND a.verification_status='healthy'
 AND i.state IN ('retained','conflicting') AND i.absent_at IS NULL AND i.deleted_at IS NULL
 AND i.verified_at IS NOT NULL AND i.observed_byte_size=m.byte_size
 AND m.byte_size<=20971520 AND m.hash_completeness='complete_triple_hash'";

/// Of each profile the photo that shows a person the most clearly, and of equal ones the first. So
/// it stays the same while new photos come in, unless one is better. The photos are looked up in
/// the archive in that order, until one is there.
const FACES: &str = "SELECT p.username::text AS username,best.id,best.sha256::text AS sha256
 FROM library.profiles p CROSS JOIN LATERAL (
  SELECT kept.id,kept.sha256 FROM (SELECT s.file_id FROM library.posts t JOIN library.post_photos s ON s.post_id=t.id
    WHERE t.profile_id=p.id AND s.file_id IS NOT NULL AND s.status<>'filtered'
    ORDER BY s.detection_confidence DESC NULLS LAST,s.file_id OFFSET 0) shown
  CROSS JOIN LATERAL (SELECT m.id,m.sha256 FROM {KEPT} AND m.id=shown.file_id LIMIT 1) kept
  LIMIT 1) best
 WHERE p.settings_updated_at IS NOT NULL AND p.deleted_at IS NULL ORDER BY p.id";

#[derive(Clone)]
pub struct LibraryRepository {
    pool: PgPool,
}
impl LibraryRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    /// The number of the active configuration and what it says.
    async fn active(&self) -> Result<(i64, ValidatedConfiguration)> {
        let active = ConfigurationRepository::new(self.pool.clone())
            .list_config_revisions()
            .await?
            .into_iter()
            .find(|revision| revision.active)
            .ok_or_else(|| Error::conflict("An active configuration is required."))?;
        Ok((active.id, ValidatedConfiguration::new(active.document)?))
    }
    /// The line that the owner used last, also when only sure photos are saved now.
    async fn last_line(&self) -> Result<f64> {
        let line: Option<f64> = sqlx::query_scalar(
            "SELECT (document#>>'{person_filter,uncertain_threshold}')::float8 FROM library.settings
             WHERE category='policy' AND name='download' AND activated_at IS NOT NULL
             AND document#>>'{person_filter,uncertain_threshold}' IS NOT NULL
             ORDER BY activated_at DESC,id DESC LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(crate::database_error)?;
        Ok(line.unwrap_or(OWNER_UNCERTAIN_THRESHOLD))
    }
    async fn state(&self, configuration: &ValidatedConfiguration) -> Result<PhotoChoiceState> {
        let last = match configuration.person_scores() {
            (Some(line), _) => line,
            (None, sure) => {
                let line = self.last_line().await?;
                // The sure score may have been lowered since.
                if sure.is_some_and(|sure| line >= sure) {
                    OWNER_UNCERTAIN_THRESHOLD
                } else {
                    line
                }
            }
        };
        state(configuration, last)
    }
}

fn state(configuration: &ValidatedConfiguration, line: f64) -> Result<PhotoChoiceState> {
    let (uncertain, sure) = configuration.person_scores();
    Ok(PhotoChoiceState {
        choice: if uncertain.is_some() {
            PhotoChoice::AnyTrace
        } else {
            PhotoChoice::Person
        },
        any_trace_from: line,
        person_from: sure
            .ok_or_else(|| Error::conflict("The active configuration judges no persons."))?,
    })
}

/// The connected computers that wait for nothing but their own beginning of the day.
async fn begin_later(db: &mut PgConnection, hours: &Hours, now: i64) -> Result<Vec<BeginsLater>> {
    let rows = sqlx::query(COMPUTERS).fetch_all(db).await;
    let one = |row: sqlx::postgres::PgRow| {
        let computer: Uuid = row.get("id");
        let own = hours.clone().of(computer);
        let opens_at = chrono::DateTime::from_timestamp(own.opens(now), 0)?.into();
        own.can_begin(now).then(|| BeginsLater {
            computer,
            name: row.get("name"),
            opens_at,
        })
    };
    let rows = rows.map_err(crate::database_error)?;
    Ok(rows.into_iter().filter_map(one).collect())
}

#[async_trait::async_trait]
impl LibraryOverview for LibraryRepository {
    async fn computers(&self, asking: Uuid) -> Result<ComputersNow> {
        let computers = super::computers::now(&self.pool, asking).await?;
        Ok(ComputersNow { computers })
    }
    async fn caption_counts(&self) -> Result<CaptionCounts> {
        let today = midnight();
        let row = sqlx::query(&format!(
            "SELECT (SELECT count(*) FROM {WITHOUT_CAPTION}) AS waiting,
             (SELECT count(*) FROM library.captions WHERE origin='model' AND created_at>={today}) AS written"
        ))
        .fetch_one(&self.pool)
        .await
        .map_err(crate::database_error)?;
        Ok(CaptionCounts {
            waiting: count(&row, "waiting")?,
            written_today: count(&row, "written")?,
        })
    }

    async fn photo_choice(&self) -> Result<PhotoChoiceState> {
        self.state(&self.active().await?.1).await
    }

    async fn choose_photos(
        &self,
        change: &PhotoChoiceChange,
        actor: &str,
    ) -> Result<PhotoChoiceState> {
        let (id, active) = self.active().await?;
        let now = self.state(&active).await?;
        change.validate(now.person_from)?;
        let line = change.any_trace_from.unwrap_or(now.any_trace_from);
        // A repeated request finds its work done.
        if now.choice == change.choice && line == now.any_trace_from {
            return Ok(now);
        }
        let configurations = ConfigurationRepository::new(self.pool.clone());
        match change.choice {
            PhotoChoice::AnyTrace => {
                configurations
                    .save_uncertain_photos(id, actor, line)
                    .await?
            }
            PhotoChoice::Person => configurations.save_sure_photos(id, actor).await?,
        };
        self.photo_choice().await
    }

    async fn speed(&self, computer: Option<Uuid>) -> Result<SpeedState> {
        let mut db = self.pool.acquire().await.map_err(crate::database_error)?;
        let now = pace::clock(&mut *db).await?;
        let speed = pace::speed(&mut *db).await?;
        let hours = pace::hours(&mut *db).await?;
        let hours = match computer {
            Some(computer) => hours.of(computer),
            None => hours,
        };
        let logins = pace::logins(&mut db, speed, hours.clone(), computer, now).await?;
        let until = logins.developing.as_ref();
        let hours = hours.while_developing(until.map(|state| state.until.utc().timestamp()));
        let mut told = HoursState::new(hours.clone(), now);
        if computer.is_none() {
            told.begin_later = begin_later(&mut db, &hours, now).await?;
        }
        Ok(SpeedState::new(speed, told, logins))
    }

    async fn change_speed(
        &self,
        change: &SpeedChange,
        actor: &str,
        computer: Option<Uuid>,
    ) -> Result<SpeedState> {
        // First, as this alone may be refused, and then nothing is changed.
        if let Some(developing) = change.developing {
            pace::develop(&self.pool, developing).await?;
        }
        // Two computers may change different parts of the hours at the same moment.
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('muselens.hours',0))")
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let before = pace::hours(&mut *transaction).await?;
        let now = pace::clock(&mut *transaction).await?;
        // A repeated request finds its work done.
        if let Some(hours) = change.hours_after(before.clone(), now, computer)? {
            pace::save_hours(&mut *transaction, &hours, actor).await?;
            let begun = hours
                .early
                .iter()
                .find(|(id, at)| before.early.get(id) != Some(at));
            if let Some((computer, _)) = begun {
                tracing::info!(event="hours_begun_early",computer_id=%computer,stage="speed","The owner let a computer begin its day at once");
            }
        }
        transaction.commit().await.map_err(crate::database_error)?;
        // Before the speed, as the apps look again when they see a faster one.
        if change.slowdown == Some(SlowdownChange::Lift) {
            pace::lift_slowdown(&self.pool).await?;
        }
        if let Some(speed) = change.speed
            && pace::speed(&self.pool).await? != speed
        {
            pace::save_speed(&self.pool, speed, actor).await?;
        }
        if change.count == Some(CountChange::Anew) {
            pace::count_anew(&self.pool, actor).await?;
        }
        self.speed(computer).await
    }

    async fn photo_sample(&self, archive: Uuid, count: u16) -> Result<PhotoSample> {
        archive_is_there(&self.pool, archive).await?;
        let photos = sqlx::query_scalar(&format!(
            "WITH kept AS MATERIALIZED (SELECT DISTINCT m.id,m.person_result FROM {KEPT}),
             doubtful AS (SELECT id FROM kept WHERE person_result IN ('no_human','uncertain')
              OR EXISTS(SELECT FROM library.post_photos p JOIN library.receipts r
               ON r.asset_id=p.id AND r.kind='asset' WHERE p.file_id=kept.id
               AND r.analysis->'report'->'analysis'->>'decision'='uncertain')
              ORDER BY random() LIMIT $2/4),
             others AS (SELECT id FROM kept WHERE id NOT IN (SELECT id FROM doubtful)
              ORDER BY random() LIMIT $2-(SELECT count(*) FROM doubtful))
             SELECT id FROM (SELECT id FROM doubtful UNION ALL SELECT id FROM others) s
             ORDER BY random()"
        ))
        .bind(archive)
        .bind(i64::from(count))
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?;
        Ok(PhotoSample { photos })
    }

    async fn kept_photo(&self, archive: Uuid, photo: i64) -> Result<Option<KeptPhoto>> {
        archive_is_there(&self.pool, archive).await?;
        let copies = sqlx::query(&format!(
            "SELECT m.byte_size,m.sha256,m.sha512,m.blake3,
             coalesce(i.relative_directory,'') AS folder,i.filename::text AS name
             FROM {KEPT} AND m.id=$2 ORDER BY i.id"
        ))
        .bind(archive)
        .bind(photo)
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?;
        let Some(first) = copies.first() else {
            return Ok(None);
        };
        let bad = |_| Error::internal("The stored photo is unreadable.");
        Ok(Some(KeptPhoto {
            identity: ByteIdentity {
                byte_size: count(first, "byte_size")?,
                sha256: first.try_get("sha256").map_err(bad)?,
                sha512: first.try_get("sha512").map_err(bad)?,
                blake3: first.try_get("blake3").map_err(bad)?,
            },
            places: copies
                .iter()
                .map(|copy| Ok((copy.try_get("folder")?, copy.try_get("name")?)))
                .collect::<std::result::Result<_, sqlx::Error>>()
                .map_err(bad)?,
        }))
    }
    async fn faces(&self, archive: Uuid) -> Result<Faces> {
        archive_is_there(&self.pool, archive).await?;
        let rows: Vec<(String, i64, String)> = sqlx::query_as(&FACES.replace("{KEPT}", KEPT))
            .bind(archive)
            .fetch_all(&self.pool)
            .await
            .map_err(crate::database_error)?;
        let face = |(username, photo, sha256)| Face {
            username,
            photo,
            sha256,
        };
        Ok(Faces {
            faces: rows.into_iter().map(face).collect(),
        })
    }
}
