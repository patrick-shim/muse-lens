//! What the app shows while a photo is handled: a small picture, the step it is at, and the
//! pauses in between. Nothing of the work depends on it.
use muselens_core::{collection::pace::WaitReason, photos::media::AssetDescriptor};
use serde_json::{Value, json};
use std::{io::Cursor, sync::Arc};

/// The longer side of the small picture.
const SIDE: u32 = 480;
/// More pixels than any photo of Instagram. Larger ones are shown without a picture.
const MOST_PIXELS: u32 = 12_000;
const MOST_MEMORY: u64 = 512 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Downloading,
    Person,
    /// Whether the NAS has it already. Only for a photo that is to be saved.
    Comparing,
    Sending,
    Sent,
    /// It is on the NAS already.
    Kept,
    NoPerson,
}
impl Step {
    fn as_str(self) -> &'static str {
        match self {
            Self::Downloading => "downloading",
            Self::Person => "person",
            Self::Comparing => "comparing",
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::Kept => "kept",
            Self::NoPerson => "no_person",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pause {
    /// The usual distance between two actions.
    Step,
    Limit,
    /// Another computer had the post that this one waited for.
    Turn,
    Rest,
    SlowDown,
}
impl Pause {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Step => "step",
            Self::Limit => "limit",
            Self::Turn => "turn",
            Self::Rest => "rest",
            Self::SlowDown => "slow_down",
        }
    }
}
impl From<WaitReason> for Pause {
    fn from(reason: WaitReason) -> Self {
        match reason {
            WaitReason::Limit => Self::Limit,
            WaitReason::Rest => Self::Rest,
            WaitReason::SlowDown | WaitReason::Stopped => Self::SlowDown,
        }
    }
}

pub struct Photo<'a> {
    post: &'a str,
    slide: u32,
    step: Step,
    picture: Option<String>,
    person: Option<f64>,
    outline: Option<[f64; 4]>,
    posted: Option<&'a str>,
    sha256: Option<&'a str>,
}
impl<'a> Photo<'a> {
    pub fn of(descriptor: &'a AssetDescriptor, step: Step) -> Self {
        Self {
            post: &descriptor.post_shortcode,
            slide: descriptor.slide_index,
            step,
            picture: None,
            person: None,
            outline: None,
            posted: None,
            sha256: None,
        }
    }
    /// Base64 of a JPEG.
    pub fn with_picture(mut self, picture: Option<String>) -> Self {
        self.picture = picture;
        self
    }
    /// How sure the detector is that somebody is in the photo.
    pub fn with_person(mut self, score: Option<f64>) -> Self {
        self.person = score.filter(|score| (0.0..=1.0).contains(score));
        self
    }
    /// Where the detector saw that person: left, top, width and height in pixels of a photo
    /// of this size. It is told as shares of the photo.
    pub fn with_outline(mut self, pixels: &Value, width: f64, height: f64) -> Self {
        let at = |index: usize| pixels[index].as_f64();
        self.outline = (|| {
            let left = (at(0)? / width).clamp(0.0, 1.0);
            let top = (at(1)? / height).clamp(0.0, 1.0);
            let right = ((at(0)? + at(2)?) / width).clamp(0.0, 1.0);
            let bottom = ((at(1)? + at(3)?) / height).clamp(0.0, 1.0);
            (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
        })();
        self
    }
    /// When the post was published, in RFC 3339.
    pub fn with_posted(mut self, posted: &'a str) -> Self {
        self.posted = Some(posted);
        self
    }
    /// The caption program tells about photos by this name.
    pub fn with_sha256(mut self, sha256: &'a str) -> Self {
        self.sha256 = Some(sha256);
        self
    }
    pub(crate) fn frame(&self) -> Value {
        json!({
            "v": 1,
            "type": "photo",
            "post": self.post,
            "slide": self.slide,
            "step": self.step.as_str(),
            "picture": self.picture,
            "person": self.person,
            "outline": self.outline,
            "posted": self.posted,
            "sha256": self.sha256,
        })
    }
}

/// None when the photo cannot be drawn small. It is still handled as always.
pub async fn small_picture(original: Arc<Vec<u8>>) -> Option<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    Some(STANDARD.encode(picture_within(original, SIDE).await?))
}
/// Read from the first bytes only.
pub(crate) fn width_of(original: &[u8]) -> Option<u32> {
    let reader = image::ImageReader::new(Cursor::new(original));
    let (width, _) = reader.with_guessed_format().ok()?.into_dimensions().ok()?;
    Some(width)
}
/// A JPEG with neither side longer than `side`.
pub(crate) async fn picture_within(original: Arc<Vec<u8>>, side: u32) -> Option<Vec<u8>> {
    tokio::task::spawn_blocking(move || draw(&original, side))
        .await
        .ok()?
}
fn draw(original: &[u8], side: u32) -> Option<Vec<u8>> {
    use image::{DynamicImage, ImageDecoder, ImageReader, Limits, codecs::jpeg::JpegEncoder};
    let mut reader = ImageReader::new(Cursor::new(original))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MOST_PIXELS);
    limits.max_image_height = Some(MOST_PIXELS);
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turned = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder)
        .ok()?
        .thumbnail(side, side);
    picture.apply_orientation(turned);
    let mut bytes = Vec::new();
    picture
        .to_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 80))
        .ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};

    #[test]
    fn a_person_is_outlined_in_shares_of_the_photo() {
        let descriptor: AssetDescriptor = serde_json::from_value(json!({
            "post_shortcode":"Post1","slide_index":1,"stable_key":"k","provider_media_id":null,"kind":"photo",
            "declared_byte_size":null,"declared_content_type":null,"file_suffix":null,"source_url_sha256":null,
            "source_host":null,"source_path":null,"observed_at":"","carousel_complete":true,"expected_assets":1
        }))
        .unwrap();
        let outline = |pixels: Value| {
            Photo::of(&descriptor, Step::Person)
                .with_outline(&pixels, 200.0, 400.0)
                .frame()["outline"]
                .clone()
        };
        assert_eq!(
            outline(json!([50, 100, 100, 200])),
            json!([0.25, 0.25, 0.5, 0.5])
        );
        // A person who reaches over the edge ends there.
        assert_eq!(
            outline(json!([-20, 300, 400, 200])),
            json!([0.0, 0.75, 1.0, 0.25])
        );
        for nobody in [Value::Null, json!([1, 2, 3]), json!([500, 0, 10, 10])] {
            assert_eq!(outline(nobody), Value::Null);
        }
    }
    #[tokio::test]
    async fn a_photo_is_drawn_small_and_an_unreadable_one_is_left_out() {
        let mut original = Vec::new();
        image::DynamicImage::new_rgb8(1440, 1800)
            .write_to(&mut Cursor::new(&mut original), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(width_of(&original), Some(1440));
        assert_eq!(width_of(b"no picture"), None);
        let small = small_picture(Arc::new(original)).await.unwrap();
        let small = image::load_from_memory(&STANDARD.decode(small).unwrap()).unwrap();
        assert_eq!((small.width(), small.height()), (384, 480));
        assert!(
            small_picture(Arc::new(b"no picture".to_vec()))
                .await
                .is_none()
        );
    }
}
