//! The bounded catalog adapter only decodes whitelisted fields.
use crate::screens::administration::AdministrationReadRepository;
use muselens_core::{
    Error, Result,
    photos::photo_catalog::{PAGE_SIZE, PhotoCatalog, PhotoPage},
};
#[async_trait::async_trait]
impl PhotoCatalog for AdministrationReadRepository {
    async fn photo_page(&self, before: Option<i64>) -> Result<PhotoPage> {
        let rows: Vec<serde_json::Value> =
            sqlx::query_scalar(include_str!("../../sql/compact/catalog_page.sql"))
                .bind(before)
                .bind(PAGE_SIZE as i64 + 1)
                .fetch_all(&self.pool)
                .await
                .map_err(crate::database_error)?;
        let photos = rows
            .into_iter()
            .map(|row| {
                serde_json::from_value(row)
                    .map_err(|_| Error::conflict("Stored photo data is invalid."))
            })
            .collect::<Result<Vec<_>>>()?;
        PhotoPage::from_descending(photos)
    }
}
