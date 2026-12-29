//! What a photo is: its bytes, its kind, its size.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ByteIdentity {
    pub byte_size: u64,
    pub sha256: String,
    pub sha512: String,
    pub blake3: String,
}
impl ByteIdentity {
    pub fn validate(&self) -> Result<()> {
        if !(1..=MAX_IMAGE_BYTES).contains(&self.byte_size)
            || !digest(&self.sha256, 64)
            || !digest(&self.sha512, 128)
            || !digest(&self.blake3, 64)
        {
            return Err(Error::invalid("Invalid bounded image byte identity."));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Photo,
    Video,
}
impl AssetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Video => "video",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageMetadata {
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub mime_type: String,
    pub file_suffix: String,
}
impl ImageMetadata {
    pub fn validate(&self) -> Result<()> {
        let accepted = match self.format.as_str() {
            "JPEG" => {
                self.mime_type == "image/jpeg"
                    && [".jpg", ".jpeg"].contains(&self.file_suffix.as_str())
            }
            "PNG" => self.mime_type == "image/png" && self.file_suffix == ".png",
            "WEBP" => self.mime_type == "image/webp" && self.file_suffix == ".webp",
            "AVIF" => self.mime_type == "image/avif" && self.file_suffix == ".avif",
            "HEIC" => self.mime_type == "image/heic" && self.file_suffix == ".heic",
            "HEIF" => self.mime_type == "image/heif" && self.file_suffix == ".heif",
            _ => false,
        };
        if !(1..=1_000_000_000).contains(&self.width)
            || !(1..=1_000_000_000).contains(&self.height)
            || !accepted
        {
            return Err(Error::invalid(
                "Image dimensions, format, MIME and suffix disagree.",
            ));
        }
        Ok(())
    }
}
