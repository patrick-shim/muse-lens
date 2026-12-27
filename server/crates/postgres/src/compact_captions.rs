//! What the owner does with captions. The rules are in `sql/compact/captions.sql`.
use muselens_core::{Error, Result, caption_rules::owner_text_is_valid};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone)]
pub struct OwnerCaptions {
    pool: PgPool,
}
impl OwnerCaptions {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    /// Save a text over the caption the page showed. `None`: another caption is current now,
    /// and nothing was saved.
    pub async fn save(&self, photo: i64, shown: Option<i64>, text: &str) -> Result<Option<i64>> {
        if !owner_text_is_valid(text) {
            return Err(Error::invalid(
                "The caption is empty, too long or unreadable.",
            ));
        }
        sqlx::query_scalar("SELECT library.save_caption($1,$2,$3)")
            .bind(photo)
            .bind(shown)
            .bind(text)
            .fetch_one(&self.pool)
            .await
            .map_err(super::rule_error)
    }
    /// Go back to an earlier caption or take an offered one. Returns the caption that is
    /// current then, or `None` as in [`Self::save`] and for a caption this photo cannot take.
    pub async fn choose(&self, photo: i64, shown: Option<i64>, wanted: i64) -> Result<Option<i64>> {
        sqlx::query_scalar("SELECT library.choose_caption($1,$2,$3)")
            .bind(photo)
            .bind(shown)
            .bind(wanted)
            .fetch_one(&self.pool)
            .await
            .map_err(super::rule_error)
    }
    /// The one open request of the photo, or `None` when the photo is not on the NAS.
    pub async fn regenerate(&self, photo: i64, requested_by: &str) -> Result<Option<Uuid>> {
        sqlx::query_scalar("SELECT library.regenerate_caption($1,$2)")
            .bind(photo)
            .bind(requested_by)
            .fetch_one(&self.pool)
            .await
            .map_err(super::rule_error)
    }
    /// False when a computer has started already.
    pub async fn cancel(&self, request: Uuid) -> Result<bool> {
        sqlx::query_scalar("SELECT library.cancel_caption($1)")
            .bind(request)
            .fetch_one(&self.pool)
            .await
            .map_err(super::rule_error)
    }
}
