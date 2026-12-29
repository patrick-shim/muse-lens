//! What the log says in the place of a name.
use muselens_core::{
    Result,
    services::control::{LogNames, LogNaming, LogProfile},
};
use sqlx::{PgPool, Row};
use std::collections::HashMap;
use uuid::Uuid;

pub struct LogNameRepository {
    pool: PgPool,
}
impl LogNameRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// The job that a line about one of these photos belongs to.
pub(crate) async fn photo_jobs(pool: &PgPool, photos: &[i64]) -> Result<HashMap<i64, Uuid>> {
    if photos.is_empty() {
        return Ok(HashMap::new());
    }
    let jobs = sqlx::query(include_str!("../../sql/compact/photo_jobs.sql"))
        .bind(photos)
        .fetch_all(pool)
        .await
        .map_err(crate::database_error)?;
    Ok(jobs
        .iter()
        .map(|row| (row.get("photo"), row.get("job_id")))
        .collect())
}

#[async_trait::async_trait]
impl LogNaming for LogNameRepository {
    async fn log_names(&self, posts: &[(String, String)], photos: &[i64]) -> Result<LogNames> {
        let profiles = sqlx::query(
            "SELECT id,username::text AS username,download_folder_name::text AS folder FROM library.profiles",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?;
        let (names, codes): (Vec<&str>, Vec<&str>) = posts
            .iter()
            .map(|(name, code)| (name.as_str(), code.as_str()))
            .unzip();
        let posts = sqlx::query(
            "SELECT u.username::text AS username,t.shortcode::text AS shortcode,t.id
               FROM unnest($1::text[],$2::text[]) AS asked(username,shortcode)
               JOIN library.profiles u ON u.username=asked.username
               JOIN library.posts t ON t.profile_id=u.id AND t.shortcode=asked.shortcode",
        )
        .bind(names)
        .bind(codes)
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?;
        Ok(LogNames {
            profiles: profiles
                .iter()
                .map(|row| LogProfile {
                    id: row.get("id"),
                    username: row.get("username"),
                    folder: row.get("folder"),
                })
                .collect(),
            posts: posts
                .iter()
                .map(|row| ((row.get("username"), row.get("shortcode")), row.get("id")))
                .collect(),
            jobs: photo_jobs(&self.pool, photos).await?,
        })
    }
}
