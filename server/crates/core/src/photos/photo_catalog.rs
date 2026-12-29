//! Administrator-only projection. No credentials, signed URLs or original bytes.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct PhotoLocation {
    pub relative_path: String,
    pub mac_path: Option<String>,
    pub windows_path: Option<String>,
    pub linux_path: Option<String>,
    pub verified_at: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub struct PhotoSource {
    pub username: String,
    pub shortcode: String,
    pub slide: i32,
    pub original_detection: Option<String>,
    pub job_ids: Vec<uuid::Uuid>,
}
#[derive(Serialize, Deserialize)]
pub struct LibraryPhoto {
    pub file_id: i64,
    pub filename: String,
    pub byte_size: i64,
    pub sha256: String,
    pub sha512: Option<String>,
    pub blake3: String,
    pub pixel_width: Option<i32>,
    pub pixel_height: Option<i32>,
    pub exif_present: Option<bool>,
    pub exif_orientation: Option<i32>,
    pub person_result: Option<String>,
    pub caption: Option<String>,
    pub caption_origin: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub locations: Vec<PhotoLocation>,
    pub sources: Vec<PhotoSource>,
}

pub const PAGE_SIZE: usize = 50;
#[derive(Serialize)]
pub struct PhotoPage {
    pub photos: Vec<LibraryPhoto>,
    pub before: Option<i64>,
}
impl PhotoPage {
    pub fn from_descending(mut photos: Vec<LibraryPhoto>) -> crate::Result<Self> {
        if photos.len() > PAGE_SIZE + 1
            || photos
                .iter()
                .any(|p| p.file_id <= 0 || p.locations.is_empty())
            || photos
                .windows(2)
                .any(|pair| pair[0].file_id <= pair[1].file_id)
        {
            return Err(crate::Error::conflict(
                "The photo catalog page is inconsistent.",
            ));
        }
        let before = if photos.len() > PAGE_SIZE {
            photos.truncate(PAGE_SIZE);
            photos.last().map(|photo| photo.file_id)
        } else {
            None
        };
        Ok(Self { photos, before })
    }
}
#[async_trait::async_trait]
pub trait PhotoCatalog: Send + Sync {
    async fn photo_page(&self, before: Option<i64>) -> crate::Result<PhotoPage>;
}
