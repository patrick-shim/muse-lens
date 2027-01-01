//! The list of a profile and its posts share a run, and each has limits of its own. What one of
//! them may not do for now the other one can go on with.
use super::*;
use crate::{
    base::cooldown::Hold,
    instagram::browser::discovery::{Begun, Discovery},
    pace::permits::is_long,
    waiting::wake::Instant,
};
use muselens_core::collection::pace::LISTS_A_DAY;

/// What the work on the posts of a job knows, however often its list is read.
#[derive(Default)]
pub(super) struct Looked {
    /// Every post that is settled for this run, also those that a visit leaves without asking.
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
    /// The job has left its posts to the next one, so none of them waits for the list any more.
    pub(super) fn forget(&mut self) -> Vec<String> {
        self.rest = None;
        std::mem::take(&mut self.posts).into_iter().collect()
    }
    /// What is left of the wait for the list, when a post needs it.
    pub(super) fn rest(&self) -> Option<Error> {
        let (rest, since) = self.rest.as_ref()?;
        Some(sooner(rest.clone(), *since, None))
    }
    /// The wait for the list goes on, so a post that is only found there is opened for nothing.
    pub(super) fn waits(&self) -> Option<Error> {
        self.rest()
            .filter(|rest| rest.hold().is_some_and(|hold| hold.seconds != Some(0)))
    }
}

pub(super) fn is_limit(error: &Error) -> bool {
    error.kind == Kind::PaceWait
        && error
            .hold()
            .is_some_and(|hold| hold.reason == WaitReason::Limit)
}
/// Whether more of the list is read while no more posts may be opened. It begins at its top each
/// time, so not while there are still posts to open.
pub(super) fn is_read_meanwhile(discovered: &Discovery, looked: &Looked) -> bool {
    let known = discovered.shortcodes.iter();
    let left = known.filter(|code| !looked.posts.contains_key(*code) && !looked.unlisted.has(code));
    left.count() < discovery::FIRST_POSTS
}
/// Whether an update may end the reading of a list, which begins at its top again after it. What
/// was read is paid twice then, so that has to be the shorter part, and little of a day.
fn may_be_left(seen: usize, shown: Option<u64>, factor: f64) -> bool {
    shown.is_some_and(|shown| 2 * seen as u64 <= shown)
        && discovery::loads(seen, factor) <= (LISTS_A_DAY / 10) as f64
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
    /// The list was cut off for so long that the job would be given back. A visit that did
    /// its part ends then, and the next one opens what is known of the same list. One that found
    /// nothing to open waits, so that the list has its time.
    fn leaves_for(job: &ClaimResponse, looked: &Looked, rest: &Error) -> bool {
        discovery::may_leave(job)
            && !looked.posts.is_empty()
            && (rest.hold()).is_some_and(|hold| hold.seconds.is_none_or(is_long))
    }
    async fn tell_left(&self) -> Result<()> {
        self.pipe
            .event(
                "The visit ends here. The rest of the list is read at another one, when enough of it may be read at once.",
                false,
            )
            .await
    }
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
            (begun, !looked.posts.is_empty()),
            &goes_on,
        )
        .await;
        if matches!(&read, Ok((discovered, _)) if discovered.left) {
            self.tell_left().await?;
        }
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
            if Self::leaves_for(job, looked, &rest)
                && let Some(left) = known.left_open()
            {
                self.tell_left().await?;
                return Ok((left, None));
            }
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
            Ok(()) if Self::leaves_for(job, looked, &rest) => match known.left_open() {
                Some(left) => {
                    self.tell_left().await?;
                    Ok((left, None))
                }
                None => Err(sooner(rest, since, None)),
            },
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
    fn only_a_visit_leaves_a_list_that_waits_for_long() {
        let job = |contract, status: &str| {
            let mut job = crate::test_http::claim(Uuid::new_v4());
            job.left_list_contract = contract;
            job.head_sync.bootstrap_status = serde_json::from_value(json!(status)).unwrap();
            job
        };
        let opened = Looked {
            posts: BTreeMap::from([("Sample1".to_owned(), PostOutcome::default())]),
            ..Looked::default()
        };
        let leaves = |job: &_, seconds| Runner::leaves_for(job, &opened, &limit(seconds));
        assert!(!Runner::leaves_for(
            &job(Some(1), "partial"),
            &Looked::default(),
            &limit(8 * 3_600)
        ));
        let visit = job(Some(1), "partial");
        assert!(leaves(&visit, 8 * 3_600));
        assert!(!leaves(&visit, 1_200));
        // The server does not know of it, or the list was read to its end before.
        assert!(!leaves(&job(None, "partial"), 8 * 3_600));
        assert!(!leaves(&job(Some(1), "ready"), 8 * 3_600));
    }
    #[test]
    fn a_list_is_left_for_an_update_only_in_its_first_half() {
        assert!(may_be_left(84, Some(922), 1.0));
        assert!(!may_be_left(500, Some(922), 1.0));
        assert!(!may_be_left(84, None, 1.0));
        assert!(may_be_left(600, Some(4_000), 1.0));
        // Too much of a day would be read twice.
        assert!(!may_be_left(700, Some(4_000), 1.0));
        assert!(may_be_left(84, Some(922), 4.0));
        assert!(!may_be_left(160, Some(922), 4.0));
    }
    #[test]
    fn posts_that_the_job_left_wait_for_no_list() {
        let mut unlisted = Unlisted::default();
        unlisted.leave("Sample1", limit(900));
        assert!(unlisted.rest().is_some());
        assert_eq!(unlisted.forget(), ["Sample1"]);
        assert!(unlisted.rest().is_none() && !unlisted.has("Sample1"));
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
