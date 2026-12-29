//! Makes the small pictures of new photos before anybody looks, so that the gallery is there at
//! once, and so that a photo that is removed later can still be told from the others.
use super::{Pictures, Size};
use muselens_core::{
    ErrorKind,
    archive::gallery::{Gallery, GalleryQuestion},
    contracts::gallery::GalleryView,
};
use std::{collections::HashSet, sync::Arc, time::Duration};
use tokio::sync::watch;

/// How often it is looked for new photos.
const EVERY: Duration = Duration::from_secs(60);
/// Between two photos, so that saving and looking go first.
const REST: Duration = Duration::from_millis(100);
const PAGE: u16 = 60;

pub(crate) struct Ready {
    library: Arc<dyn Gallery>,
    pictures: Pictures,
    /// Photos that need nothing more, also those that nobody can draw.
    done: HashSet<i64>,
    /// The whole month was gone through once. From then on only the newest are looked at.
    whole: bool,
}
impl Ready {
    pub(crate) fn new(library: Arc<dyn Gallery>, pictures: Pictures) -> Self {
        Self {
            library,
            pictures,
            done: HashSet::new(),
            whole: false,
        }
    }
    pub(crate) async fn run(mut self, mut stop: watch::Receiver<bool>) {
        loop {
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                _ = stop.wait_for(|stopped| *stopped) => return,
            }
            tokio::select! {
                made = self.round() => {
                    if made > 0 {
                        tracing::info!(event="thumbnails_ready",photos=made,"Small pictures of new photos were made");
                    }
                }
                _ = stop.wait_for(|stopped| *stopped) => return,
            }
        }
    }
    /// The photos of the last 30 days, the newest first. It ends early when the database, the
    /// archive or the disk gives nothing, and the next round goes on. Gives how many were made.
    pub(crate) async fn round(&mut self) -> usize {
        let mut question = GalleryQuestion {
            view: GalleryView::Month,
            limit: PAGE,
            ..GalleryQuestion::default()
        };
        let mut made = 0;
        loop {
            let Ok(page) = self.library.page(&question).await else {
                return made;
            };
            let mut fresh = false;
            for photo in page.photos {
                if self.done.contains(&photo.id) {
                    continue;
                }
                fresh = true;
                match self.one(photo.id).await {
                    Some(new) => made += usize::from(new),
                    None => return made,
                }
                self.done.insert(photo.id);
            }
            let next = page.next_cursor.and_then(|next| next.parse().ok());
            if next.is_none() || (self.whole && !fresh) {
                self.whole = true;
                return made;
            }
            question.cursor = next;
        }
    }
    /// Whether it was made now. `None`: not possible at this moment.
    async fn one(&self, id: i64) -> Option<bool> {
        let Some(photo) = self.library.file(id).await.ok()? else {
            return Some(false);
        };
        if self.pictures.has(&photo.sha256, Size::Small).await {
            return Some(false);
        }
        let sha256 = photo.sha256.clone();
        match self.pictures.small(photo, Size::Small).await {
            Ok(_) => {}
            Err(error) if error.kind == ErrorKind::NotFound => return Some(false),
            Err(_) => return None,
        }
        tokio::time::sleep(REST).await;
        // A disk that is nearly full keeps none, so more of them would be for nothing.
        self.pictures
            .has(&sha256, Size::Small)
            .await
            .then_some(true)
    }
}
