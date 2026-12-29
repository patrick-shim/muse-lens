//! What the gallery asks the library, and how a page of it goes on.
use crate::{
    Error, Result,
    contracts::gallery::{
        CaptionsMissing, GalleryCounts, GalleryFolders, GalleryPage, GalleryView, PhotoDetail,
    },
    photos::media::ByteIdentity,
};
use async_trait::async_trait;

pub const LARGEST_PAGE: u16 = 200;
/// Words of one search.
const WORDS: usize = 12;

/// The last photo of a page. The next one begins after it, whatever arrived meanwhile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cursor {
    pub id: i64,
    pub post: i64,
    pub slide: i64,
    /// The time that the list goes by, as the database writes it. Empty without one.
    pub at: String,
}
impl std::fmt::Display for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}.{}", self.id, self.post, self.slide, self.at)
    }
}
impl std::str::FromStr for Cursor {
    type Err = Error;
    fn from_str(text: &str) -> Result<Self> {
        let wrong = || Error::invalid("The page of photos is not known.");
        let mut parts = text.splitn(4, '.');
        let mut number = || parts.next()?.parse().ok();
        let (id, post, slide) = (number(), number(), number());
        let at = parts.next().filter(|at| {
            at.len() <= 40
                && at
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b" -:.+TZ".contains(&b))
        });
        match (id, post, slide, at) {
            (Some(id), Some(post), Some(slide), Some(at)) => Ok(Self {
                id,
                post,
                slide,
                at: at.into(),
            }),
            _ => Err(wrong()),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GalleryQuestion {
    pub view: GalleryView,
    /// Only this folder. All of a folder come in the order of its posts.
    pub folder: Option<String>,
    /// Every one of these has to be in the caption.
    pub words: Vec<String>,
    /// Only those without a caption for this reason, of [`CaptionsMissing`]. The view is
    /// `WithoutCaption`, which alone has no photos that get none by themselves.
    pub reason: Option<String>,
    pub cursor: Option<Cursor>,
    pub limit: u16,
}
impl GalleryQuestion {
    pub fn words(text: &str) -> Result<Vec<String>> {
        let words: Vec<_> = text.split_whitespace().map(str::to_owned).collect();
        (words.len() <= WORDS && !text.contains('\0'))
            .then_some(words)
            .ok_or_else(|| Error::invalid("The search is too long."))
    }
}

/// The bytes of a photo and where to find them.
#[derive(Debug, Clone)]
pub struct PhotoFile {
    /// `None`: not every checksum is known, so nobody could tell whether a file is it.
    pub identity: Option<ByteIdentity>,
    pub sha256: String,
    /// Folder and name of every copy that the archive should hold, those in the trash last.
    pub places: Vec<(String, String)>,
}

/// What became of a change of a caption.
#[derive(Debug, Clone)]
pub enum CaptionOutcome {
    Done(Box<PhotoDetail>),
    /// Another caption counts now than the owner saw.
    Changed(Box<PhotoDetail>),
}

/// The photos of the library, for the owner to look through. `None`: no such photo.
#[async_trait]
pub trait Gallery: Send + Sync {
    async fn page(&self, question: &GalleryQuestion) -> Result<GalleryPage>;
    async fn counts(&self) -> Result<GalleryCounts>;
    async fn missing(&self) -> Result<CaptionsMissing>;
    async fn folders(&self) -> Result<GalleryFolders>;
    async fn photo(&self, id: i64) -> Result<Option<PhotoDetail>>;
    async fn file(&self, id: i64) -> Result<Option<PhotoFile>>;
    async fn save_caption(
        &self,
        id: i64,
        shown: Option<i64>,
        text: &str,
    ) -> Result<Option<CaptionOutcome>>;
    async fn choose_caption(
        &self,
        id: i64,
        shown: Option<i64>,
        wanted: i64,
    ) -> Result<Option<CaptionOutcome>>;
    /// Asks a computer for a new caption, once however often it is said.
    async fn ask_caption(&self, id: i64, actor: &str) -> Result<Option<CaptionOutcome>>;
    /// `Changed`: a computer has begun already.
    async fn call_off_caption(&self, id: i64) -> Result<Option<CaptionOutcome>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_comes_back_as_it_went_and_nothing_else_is_one() {
        for at in [
            "",
            "2026-01-02 03:04:05.678901+00",
            "2026-01-02T03:04:05.6Z",
        ] {
            let cursor = Cursor {
                id: 7,
                post: 3,
                slide: -2,
                at: at.into(),
            };
            assert_eq!(cursor.to_string().parse::<Cursor>().unwrap(), cursor);
        }
        for wrong in ["", "7", "7.3.2", "x.3.2.", "7.3.2.now", "7.3.2.'"] {
            assert!(wrong.parse::<Cursor>().is_err(), "{wrong}");
        }
    }
}
