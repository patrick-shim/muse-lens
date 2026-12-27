//! Links between photos and their places, inside a transaction of the caller. The rules
//! are in `sql/compact/photos.sql`, `moves.sql` and `photo_library.sql`.
use scrapper_core::Result;
use sqlx::PgConnection;

/// Whether a photo is on the NAS, and what a post with it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct PhotoPresence {
    pub file_id: i64,
    pub present: bool,
    /// The photo itself, or its most recent edit that is there. `None` when nothing is.
    pub shown_file_id: Option<i64>,
    /// Whether it belongs on the list of removed photos.
    pub removed: bool,
}
pub async fn presence(db: &mut PgConnection, photos: &[i64]) -> Result<Vec<PhotoPresence>> {
    sqlx::query_as(
        "SELECT file_id,present,shown_file_id,removed FROM library.photo_presence
         WHERE file_id=ANY($1) ORDER BY file_id",
    )
    .bind(photos)
    .fetch_all(db)
    .await
    .map_err(super::rule_error)
}
/// `copy` lies at a path where `original` was. False when it is a photo of its own.
pub async fn link_edited(db: &mut PgConnection, copy: i64, original: i64) -> Result<bool> {
    sqlx::query_scalar("SELECT library.link_edited_photo($1,$2)")
        .bind(copy)
        .bind(original)
        .fetch_one(db)
        .await
        .map_err(super::rule_error)
}
/// Where a file of a place is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewPath<'a> {
    pub place: i64,
    pub folder: &'a str,
    pub name: &'a str,
    /// Another file has the same name except for case or Unicode form.
    pub conflicting: bool,
}
/// Record new paths of places together, so that two of them can exchange names. The same
/// path again starts or ends only a name collision.
pub async fn record_paths(db: &mut PgConnection, paths: &[NewPath<'_>], actor: &str) -> Result<()> {
    let places: Vec<i64> = paths.iter().map(|path| path.place).collect();
    let folders: Vec<&str> = paths.iter().map(|path| path.folder).collect();
    let names: Vec<&str> = paths.iter().map(|path| path.name).collect();
    let conflicting: Vec<bool> = paths.iter().map(|path| path.conflicting).collect();
    sqlx::query("SELECT library.record_paths($1,$2,$3,$4,$5)")
        .bind(places)
        .bind(folders)
        .bind(names)
        .bind(conflicting)
        .bind(actor)
        .execute(db)
        .await
        .map_err(super::rule_error)?;
    Ok(())
}
