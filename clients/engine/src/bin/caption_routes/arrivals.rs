//! Whether something new came for the program while or after it wrote, so that a photo gets its
//! caption soon after the server has it.
use super::*;
use muselens_client_engine::captions::caption_server::CaptionServer;
use std::time::SystemTime;

/// Passes begin at least so far apart, also while the app saves one photo after another.
pub(crate) const APART: Duration = Duration::from_secs(3);
/// The app tells of a photo when it has sent it, and the library has it a little later. So long
/// after a pass began the program goes on to look for one.
const STAYS: Duration = Duration::from_secs(30);
const LOOKS_EVERY: Duration = Duration::from_secs(2);

/// What was there when a pass began.
pub(crate) struct Arrivals {
    began: Instant,
    news: Option<Vec<u8>>,
    program: Option<SystemTime>,
    /// The newest photos without a caption.
    first: Vec<i64>,
    /// What the owner asked for.
    asked: Vec<(i64, Uuid)>,
}
impl Arrivals {
    pub fn since(
        began: Instant,
        news: Option<Vec<u8>>,
        first: Vec<i64>,
        asked: Vec<(i64, Uuid)>,
    ) -> Self {
        Self {
            began,
            news,
            program: program(),
            first,
            asked,
        }
    }
    /// The app has saved photos meanwhile. They are the first of the next pass.
    pub fn told(&self, dir: &Path) -> bool {
        self.began.elapsed() >= APART && report::news(dir) != self.news
    }
    /// Waits a while for new photos. False when none came.
    pub async fn wait(&self, dir: &Path, server: &CaptionServer) -> bool {
        tokio::time::sleep(APART.saturating_sub(self.began.elapsed())).await;
        loop {
            // The next version of this program is started by the app.
            if program() != self.program {
                return false;
            }
            if self.told(dir) {
                return true;
            }
            // Without an answer the next look or the next start finds them.
            if let Ok(page) = server.waiting(i64::MAX).await
                && self.is_new(page.photos.iter().map(|offer| offer.photo))
            {
                return true;
            }
            if let Ok(page) = server.asked(i64::MAX).await
                && self.is_asked(page.photos.iter().map(|offer| (offer.photo, offer.request)))
            {
                return true;
            }
            if self.began.elapsed() >= STAYS {
                return false;
            }
            tokio::time::sleep(LOOKS_EVERY).await;
        }
    }
    /// The owner asked for a caption meanwhile.
    fn is_asked(&self, mut now: impl Iterator<Item = (i64, Option<Uuid>)>) -> bool {
        now.any(|(id, request)| request.is_some_and(|one| !self.asked.contains(&(id, one))))
    }
    /// Older photos move up when newer ones have their captions. They are not new.
    fn is_new(&self, mut now: impl Iterator<Item = i64>) -> bool {
        let oldest = self.first.iter().min();
        now.any(|id| !self.first.contains(&id) && oldest.is_none_or(|oldest| id > *oldest))
    }
}
/// When the file of this program was written. The app replaces it while it runs.
fn program() -> Option<SystemTime> {
    let file = std::env::current_exe().ok()?;
    std::fs::metadata(file).ok()?.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_photo_that_was_not_there_before_begins_another_pass() {
        let since = |first: &[i64]| Arrivals::since(Instant::now(), None, first.to_vec(), vec![]);
        let new = |first: &[i64], now: &[i64]| since(first).is_new(now.iter().copied());
        assert!(!new(&[], &[]));
        assert!(new(&[], &[7]));
        assert!(new(&[7, 5], &[8, 7, 5]));
        // Between two that failed.
        assert!(new(&[7, 5], &[7, 6, 5]));
        // Those that failed, and older ones that moved up.
        assert!(!new(&[7, 5], &[7, 5, 4, 3]));
        assert!(!new(&[7, 5], &[4, 3]));
    }
    #[test]
    fn what_the_owner_asks_for_begins_another_pass() {
        let (first, again) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let known = Arrivals::since(Instant::now(), None, vec![], vec![(7, first)]);
        let asked =
            |photo, request| known.is_asked([(9, None), (photo, Some(request))].into_iter());
        assert!(!asked(7, first));
        assert!(asked(7, again) && asked(3, first));
    }
    #[test]
    fn what_the_app_tells_counts_when_the_pass_is_old_enough() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let long_ago = Instant::now().checked_sub(APART).unwrap();
        let old = Arrivals::since(long_ago, report::news(&folder), vec![], vec![]);
        let young = Arrivals::since(Instant::now(), report::news(&folder), vec![], vec![]);
        assert!(!old.told(&folder));
        bootstrap::atomic_private(&folder.join("new-photos"), b"1", true).unwrap();
        assert!(old.told(&folder));
        assert!(!young.told(&folder));
    }
}
