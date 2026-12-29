mod jobs;
mod pages;
mod session;
use super::*;
use crate::sign_in::tests::{SessionProbe, sign_in};

struct CatalogProbe;
#[async_trait::async_trait]
impl muselens_core::photos::photo_catalog::PhotoCatalog for CatalogProbe {
    async fn photo_page(
        &self,
        before: Option<i64>,
    ) -> muselens_core::Result<muselens_core::photos::photo_catalog::PhotoPage> {
        use muselens_core::photos::photo_catalog::PhotoPage;
        assert!(matches!(before, None | Some(2)));
        let photos = (1..before.unwrap_or(52))
            .rev()
            .map(|id| {
                serde_json::from_value(json!({
                    "file_id":id, "filename":format!("사진-{id}.jpg"), "byte_size":42,
                    "sha256":"a".repeat(64), "blake3":"b".repeat(64),
                    "locations":[{"relative_path":format!("folder/{id}.jpg")}], "sources":[]
                }))
                .unwrap()
            })
            .collect();
        PhotoPage::from_descending(photos)
    }
}
