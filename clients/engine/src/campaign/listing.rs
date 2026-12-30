//! The list of a profile and its posts share a run, and each has limits of its own. What one of
//! them may not do for now the other one can go on with.
use super::*;
use crate::{
    base::cooldown::Hold,
    instagram::browser::discovery::{Begun, Discovery},
    waiting::wake::Instant,
};
use muselens_core::collection::pace::LISTS_A_DAY;

/// What the work on the posts of a job knows, however often its list is read.
#[derive(Default)]
pub(super) struct Looked {
    pub(super) posts: BTreeMap<String, PostOutcome>,
    pub(super) unresolved: BTreeSet<String>,
    pub(super) row: failure::Row,
    pub(super) unlisted: Unlisted,
}
/// Posts whose link has to be found in the list when no more of it may be read.
#[derive(Default)]
pub(super) struct Unlisted {
    posts: BTreeSet<String>,
    rest: Option<(Error, Instant)>,
}
impl Unlisted {
    pub(super) fn has(&self, shortcode: &str) -> bool {
        self.posts.contains(shortcode)
    }
    pub(super) fn leave(&mut self, shortcode: &str, rest: Error) {
        self.posts.insert(shortcode.to_owned());
        self.rest = Some((rest, Instant::now()));
    }
    /// What is left of the wait for the list, when a post needs it.
    pub(super) fn rest(&self) -> Option<Error> {
        let (rest, since) = self.rest.as_ref()?;
        Some(sooner(rest.clone(), *since, None))
    }
}

/// So many posts one counted scroll of a list shows. At a slowed pace every scroll counts, and
/// not only those that load more posts.
const POSTS_A_LOAD: i64 = 12;
const POSTS_A_SCROLL: i64 = 4;

pub(super) fn is_limit(error: &Error) -> bool {
    error.kind == Kind::PaceWait
        && error
            .hold()
            .is_some_and(|hold| hold.reason == WaitReason::Limit)
}
/// Whether a list that was cut off is read again while no more posts may be opened. It begins at
/// its top each time. One that already took half a day's loads until where it was cut off would
/// mostly use up those of every day and be cut off again, so its known posts come first.
pub(super) fn is_read_meanwhile(known: i64, factor: f64) -> bool {
    2.0 * loads(known, factor) <= LISTS_A_DAY as f64
}
/// What it costs to see so many posts of a list.
fn loads(posts: i64, factor: f64) -> f64 {
    let shown = if factor > 1.0 {
        POSTS_A_SCROLL
    } else {
        POSTS_A_LOAD
    };
    (posts / shown) as f64 * factor
}
/// Whether an update may end the reading of a list, which begins at its top again after it. What
/// was read is paid twice then, so that has to be the shorter part, and little of a day.
fn may_be_left(seen: usize, shown: Option<u64>, factor: f64) -> bool {
    let seen = seen as u64;
    shown.is_some_and(|shown| 2 * seen <= shown)
        && loads(seen as i64, factor) <= (LISTS_A_DAY / 10) as f64
}
/// The rest of the list since then, or that of the posts when it is over sooner.
fn sooner(list: Error, since: Instant, posts: Option<Error>) -> Error {
    let Some(mut rest) = list.hold() else {
        return list;
    };
    let passed = since.elapsed().as_secs();
    rest.seconds = rest.seconds.map(|seconds| seconds.saturating_sub(passed));
    let first = |hold: Hold| hold.seconds.unwrap_or(u64::MAX);
    match posts {
        Some(posts) if posts.hold().is_some_and(|hold| first(hold) < first(rest)) => posts,
        _ => list.with_hold(Some(rest)),
    }
}

impl Runner {
    /// Reads the list. When no more of it may be loaded today, the posts that it showed until
    /// then are opened before the job is given back.
    pub(super) async fn read_list(
        &self,
        browser: &mut Browser,
        work: &Work<'_>,
        begun: Option<Begun>,
        looked: &mut Looked,
    ) -> Result<(Discovery, Option<Begun>)> {
        let (job, lease) = (work.job, work.lease);
        let goes_on = async |seen: usize, shown: Option<u64>| {
            if may_be_left(seen, shown, self.pace.factor()) {
                self.make_way.check(&self.api, &self.pipe).await?;
            }
            Ok(())
        };
        let read = discovery::discover(
            browser,
            &self.api,
            job,
            &self.journal,
            lease,
            begun,
            &goes_on,
        )
        .await;
        let rest = match read {
            Err(rest) if is_limit(&rest) && discovery::goes_on(job, work.settings) => rest,
            read => return read,
        };
        let since = Instant::now();
        let mut known = match discovery::known(&self.api, job, lease, &self.pipe).await {
            Ok(known) => known,
            // The day had nothing left before the first post was seen, so the server knows of no
            // list of this run yet.
            Err(error) if error.kind == Kind::Conflict => return Err(rest),
            Err(error) => return Err(error),
        };
        if known
            .shortcodes
            .iter()
            .all(|code| looked.posts.contains_key(code))
        {
            return Err(rest);
        }
        self.pipe
            .event(
                "No more of the list may be read for now. Meanwhile the posts that it showed are opened.",
                false,
            )
            .await?;
        work.checkpoint_profile.set(CheckpointProfile::Pending);
        self.refresh_progress(job).await?;
        match self
            .process_discovered(browser, work, &mut known, looked)
            .await
        {
            Err(posts) if is_limit(&posts) => Err(sooner(rest, since, Some(posts))),
            Err(error) if !error.is_of_these_posts() => Err(error),
            _ => Err(sooner(rest, since, None)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(seconds: u64) -> Error {
        Error::held(Hold {
            reason: WaitReason::Limit,
            seconds: Some(seconds),
        })
    }
    #[test]
    fn a_list_is_read_meanwhile_only_when_it_can_come_to_its_end() {
        assert!(is_read_meanwhile(0, 8.0));
        assert!(is_read_meanwhile(1_112, 1.0));
        // After a 429 a day has the scrolls for about 500 posts.
        assert!(is_read_meanwhile(250, 4.0));
        assert!(!is_read_meanwhile(300, 4.0));
        assert!(!is_read_meanwhile(4_000, 1.0));
    }
    #[test]
    fn a_list_is_left_for_an_update_only_in_its_first_half() {
        assert!(may_be_left(84, Some(922), 1.0));
        assert!(!may_be_left(500, Some(922), 1.0));
        assert!(!may_be_left(84, None, 1.0));
        assert!(may_be_left(600, Some(4_000), 1.0));
        // Too much of a day would be read twice.
        assert!(!may_be_left(700, Some(4_000), 1.0));
        assert!(!may_be_left(84, Some(922), 4.0));
    }
    #[test]
    fn the_run_goes_on_with_what_may_be_done_first() {
        let seconds = |error: Error| error.hold().unwrap().seconds.unwrap();
        let now = Instant::now;
        assert_eq!(seconds(sooner(limit(50_000), now(), Some(limit(900)))), 900);
        assert_eq!(
            seconds(sooner(limit(5_000), now(), Some(limit(9_000)))),
            5_000
        );
        assert_eq!(seconds(sooner(limit(5_000), now(), None)), 5_000);
        assert!(!is_limit(&Error::new(Kind::PaceWait)));
        assert!(is_limit(&limit(1)));
    }
}
