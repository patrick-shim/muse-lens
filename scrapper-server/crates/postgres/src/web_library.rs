//! What the connected apps show and set for the whole library.
use super::{
    configurations::ConfigurationRepository,
    web_progress::{TODAY, count},
};
use scrapper_core::{
    Error, Result,
    configuration::ValidatedConfiguration,
    contracts::web::{CaptionCounts, PhotoChoice, PhotoChoiceState},
    control::Configurations,
    web_views::{ANY_TRACE_FROM, LibraryOverview},
};
use sqlx::PgPool;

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
}

fn state(configuration: &ValidatedConfiguration) -> Result<PhotoChoiceState> {
    let (uncertain, sure) = configuration.person_scores();
    Ok(PhotoChoiceState {
        choice: if uncertain.is_some() {
            PhotoChoice::AnyTrace
        } else {
            PhotoChoice::Person
        },
        any_trace_from: uncertain.unwrap_or(ANY_TRACE_FROM),
        person_from: sure
            .ok_or_else(|| Error::conflict("The active configuration judges no persons."))?,
    })
}

#[async_trait::async_trait]
impl LibraryOverview for LibraryRepository {
    async fn caption_counts(&self) -> Result<CaptionCounts> {
        // The same photos that `caption_offers.sql` hands out, of every folder.
        let row = sqlx::query(&format!(
            "SELECT
             (SELECT count(*) FROM library.photos m WHERE m.current_caption_id IS NULL
                AND (m.person_result IS NULL OR m.person_result IN ('human','uncertain'))
                AND m.hash_completeness='complete_triple_hash'
                AND EXISTS(SELECT FROM library.photo_locations i WHERE i.file_id=m.id
                  AND i.state IN ('retained','conflicting') AND i.absent_at IS NULL AND i.deleted_at IS NULL
                  AND i.verified_at IS NOT NULL)) AS waiting,
             (SELECT count(*) FROM library.captions WHERE origin='model' AND created_at>={TODAY}) AS written"
        ))
        .fetch_one(&self.pool)
        .await
        .map_err(super::database_error)?;
        Ok(CaptionCounts {
            waiting: count(&row, "waiting")?,
            written_today: count(&row, "written")?,
        })
    }

    async fn photo_choice(&self) -> Result<PhotoChoiceState> {
        state(&self.active().await?.1)
    }

    async fn choose_photos(&self, choice: PhotoChoice, actor: &str) -> Result<PhotoChoiceState> {
        let (id, active) = self.active().await?;
        let now = state(&active)?;
        // A repeated request finds its work done.
        if now.choice == choice {
            return Ok(now);
        }
        let configurations = ConfigurationRepository::new(self.pool.clone());
        match choice {
            PhotoChoice::AnyTrace => {
                configurations
                    .save_uncertain_photos(id, actor, ANY_TRACE_FROM)
                    .await?
            }
            PhotoChoice::Person => configurations.save_sure_photos(id, actor).await?,
        };
        self.photo_choice().await
    }
}
