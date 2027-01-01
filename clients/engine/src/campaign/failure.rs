//! What the server is told when the work on a profile ends without its result.
use super::*;
use muselens_core::base::refusals::Answer;
use std::cell::RefCell;

/// Posts of this run whose pages showed neither a date nor a photo, as long as none did. Such a
/// post is passed over, and the server has it tried again only a few times. When the pages of
/// Instagram change, that must not happen to all of them.
#[derive(Default)]
pub(super) struct Unread {
    posts: Cell<u32>,
    one_was_read: Cell<bool>,
    /// Posts without one judged photo, one after the other. The detector is the same for every
    /// profile, so these are counted over all of them.
    unjudged: Cell<u32>,
    of_job: RefCell<OfJob>,
}
/// Posts that failed one after the other.
#[derive(Default)]
pub(super) struct Row {
    pub(super) failed: u32,
    /// So many of them were refused by the server.
    refused: u32,
}
impl Row {
    /// One more. With `most` of them the job ends, and is told as refused by the server only when
    /// no page had a part in it.
    pub(super) fn add(&mut self, error: &Error, most: u32) -> Result<()> {
        self.failed += 1;
        self.refused += u32::from(error.is_refusal());
        if self.failed < most {
            return Ok(());
        }
        let end = Error::new(Kind::PostFailureCeiling);
        Err(if error.is_refusal() && self.refused < self.failed {
            end
        } else {
            end.because_of(error)
        })
    }
}
/// What says something about the profile of one job only.
#[derive(Default)]
struct OfJob {
    id: Option<Uuid>,
    /// By name, as a job that goes on opens them again.
    of_others: BTreeSet<String>,
    /// A post showed the name of the profile, so that it still has it.
    named: bool,
    /// Posts that the server refused since the job was claimed. No page is to blame for them.
    refused: u64,
    /// The last answer of the server about a post that could not be read.
    answer: Option<Error>,
}
impl Unread {
    /// More than a few that nobody can read can meet, and fewer than an owner would miss.
    const TOO_MANY: u32 = 10;

    pub(super) fn read(&self) {
        self.one_was_read.set(true);
        self.of_job.borrow_mut().named = true;
    }
    /// One post of this job was of the profile, or names it beside its author.
    pub(super) fn knows_the_profile(&self) -> bool {
        self.of_job.borrow().named
    }
    /// A photo was judged, so the detector works.
    pub(super) fn judged(&self) {
        self.unjudged.set(0);
    }
    /// Whether the detector is at fault: `most` posts had a photo that it could not judge, and it
    /// judged no other photo between them.
    pub(super) fn is_no_photo_judged(&self, error: &Error, most: u32) -> bool {
        if error.kind == Kind::Analysis {
            self.unjudged.set(self.unjudged.get() + 1);
        }
        error.kind == Kind::Analysis && self.unjudged.get() >= most
    }
    /// Another profile begins, or the same one goes on.
    pub(super) fn next_job(&self, id: Uuid) {
        let mut job = self.of_job.borrow_mut();
        if job.id != Some(id) {
            *job = OfJob::default();
        }
        job.id = Some(id);
        job.refused = 0;
        job.answer = None;
    }
    pub(super) fn heard(&self, error: &Error) {
        let mut job = self.of_job.borrow_mut();
        if error.is_unread() {
            job.answer = Some(error.clone());
        }
        job.refused += u64::from(error.is_refusal());
    }
    pub(super) fn refused(&self) -> u64 {
        self.of_job.borrow().refused
    }
    /// The end of a job that left posts for later, and why if that was the server.
    pub(super) fn left_some(&self) -> Error {
        let end = Error::new(Kind::IncompleteWork);
        match &self.of_job.borrow().answer {
            Some(answer) => end.because_of(answer),
            None => end,
        }
    }
    /// The posts of before are at another name now, and not one is at this one. The rest of them
    /// need not be opened to know that.
    pub(super) fn is_of_others(&self, shortcode: &str, error: &Error) -> bool {
        const ENOUGH: usize = 3;
        if !error.is_other_post() {
            return false;
        }
        let mut job = self.of_job.borrow_mut();
        // A name that still stands beside another author was not given up.
        if error.names_the_profile() {
            job.named = true;
            return false;
        }
        job.of_others.insert(shortcode.to_owned());
        !job.named && job.of_others.len() >= ENOUGH
    }
    /// False: so many that it is the page and not the posts.
    pub(super) fn may_pass_over(&self, error: &Error) -> bool {
        if matches!(error.kind, Kind::Publication | Kind::Media) {
            self.posts.set(self.posts.get() + 1);
        }
        self.one_was_read.get() || self.posts.get() < Self::TOO_MANY
    }
}

impl Runner {
    /// Once for each job. A server that refuses the same again has another reason. A lease that
    /// was lost may only have been renewed too late.
    pub(super) fn looks_again(&self, job: Uuid, error: &Error) -> bool {
        let looks = match error.answer() {
            Some(answer) => answer == Answer::LookAgain && error.kind != Kind::Cancelled,
            None => {
                error.is_refused_end() || error.is_disagreement() || error.kind == Kind::LeaseLost
            }
        };
        looks && self.looked_again != Some(job)
    }
    pub(super) async fn resolve_failure_and_refresh(
        &self,
        job: &ClaimResponse,
        s: &Settings,
        error: &Error,
    ) -> Result<()> {
        let settlement = self.resolve_failure(job, s, error).await;
        // Whole-post refreshes are bypassed by a fatal carousel error. This one
        // identity-bound read updates only presentation; it cannot replace the
        // settlement outcome or discard the last authenticated counts on failure.
        let _ = self.refresh_progress(job).await;
        settlement
    }
    pub(super) async fn resolve_failure(
        &self,
        job: &ClaimResponse,
        s: &Settings,
        error: &Error,
    ) -> Result<()> {
        let mut body = lease_body(job);
        let slept = self.slept_through(error);
        let again = !slept && self.looks_again(job.job_id, error);
        let (operation, route) = if slept
            || again
            || (matches!(
                error.kind,
                Kind::Stopped
                    | Kind::Cancelled
                    | Kind::PostFailureCeiling
                    | Kind::IncompleteWork
                    | Kind::PaceWait
                    | Kind::OtherLogin
                    | Kind::PageLanguage
                    | Kind::ProfileReplaced
                    | Kind::RateLimited
                    | Kind::ServerUpdate
                    | Kind::AppUpdate
                    | Kind::NetworkAway
                    | Kind::StorageAway
            ) && !self.passes_over(error))
            || error.is_grid_route_refusal()
        {
            body["reason"] = json!(match error.kind {
                _ if slept => "computer_slept",
                Kind::Stopped | Kind::OtherLogin | Kind::PageLanguage | Kind::ProfileReplaced => {
                    "operator_requested"
                }
                _ if error.is_person_check_unavailable() => "person_check_unavailable",
                Kind::PostFailureCeiling => "consecutive_recoverable_post_failures",
                Kind::IncompleteWork => "deferred_acquisition_errors",
                Kind::ServerUpdate => "server_update",
                Kind::AppUpdate => "app_update",
                Kind::NetworkAway => "network_away",
                Kind::StorageAway => "storage_away",
                // The work itself did not fail, so it uses up no attempt of the job.
                Kind::PaceWait | Kind::RateLimited => error
                    .hold()
                    .map_or("instagram_rate_limit", |hold| hold.release_reason()),
                _ if error.is_grid_route_refusal() => "profile_grid_route_refused",
                _ if again => "posts_unfinished",
                _ => "cancel_requested",
            });
            ("job.release", "release")
        } else {
            body["error_type"] = json!(format!("{:?}", error.kind));
            body["error_message"] = json!(error.diagnostic());
            body["retryable"] = json!(
                !matches!(
                    error.kind,
                    Kind::Protocol | Kind::Validation | Kind::Conflict
                ) && !self.passes_over(error)
            );
            ("job.fail", "fail")
        };
        let request = envelope(job.job_id, None, None, &body)?;
        let acknowledgement: JobStatusResponse = self
            .api
            .mutation(
                &mutation(&self.journal, job, s, operation, &request),
                &format!("/api/v1/jobs/{}/{route}", job.job_id),
                &body,
                false,
                |value| {
                    accept_status(
                        value,
                        if operation == "job.release" {
                            &["queued", "cancelled"]
                        } else if body["retryable"] == true {
                            &["queued", "failed", "cancelled"]
                        } else {
                            &["failed", "cancelled"]
                        },
                    )
                },
            )
            .await?;
        self.journal.forget_last_run()?;
        if acknowledgement.status == "cancelled" {
            return Err(Error::new(Kind::Cancelled));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pages_that_nobody_can_read_end_the_run() {
        let page = Error::new(Kind::Media);
        let unread = Unread::default();
        for _ in 0..50 {
            assert!(unread.may_pass_over(&Error::new(Kind::Download)));
        }
        for _ in 1..Unread::TOO_MANY {
            assert!(unread.may_pass_over(&page));
        }
        assert!(!unread.may_pass_over(&page));
        // One that can be read proves that the page is as it was.
        unread.read();
        assert!(unread.may_pass_over(&page));
    }

    #[test]
    fn a_detector_that_judges_no_photo_of_many_posts_is_at_fault() {
        let (photo, page) = (Error::new(Kind::Analysis), Error::new(Kind::Media));
        let unread = Unread::default();
        assert!(!unread.is_no_photo_judged(&photo, 3) && !unread.is_no_photo_judged(&photo, 3));
        // One judged photo proves that the detector works.
        unread.judged();
        assert!(!unread.is_no_photo_judged(&photo, 3) && !unread.is_no_photo_judged(&photo, 3));
        // Neither another failure nor another profile says anything about the detector.
        assert!(!unread.is_no_photo_judged(&page, 3));
        unread.next_job(Uuid::from_u128(2));
        assert!(unread.is_no_photo_judged(&photo, 3));
    }

    #[test]
    fn posts_that_are_all_of_somebody_else_are_asked_about_and_one_or_two_are_not() {
        let other = Error::new(Kind::Validation)
            .at_local_operation(crate::base::error::LocalOperation::MediaObservation);
        let unread = Unread::default();
        let (first, second) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let asks = |post: &str| unread.is_of_others(post, &other);
        unread.next_job(first);
        assert!(!asks("One") && !unread.is_of_others("Page", &Error::new(Kind::Media)));
        // The job goes on after a sleep and opens the same post again.
        unread.next_job(first);
        assert!(!asks("One") && !asks("Two"));
        assert!(asks("Three") && !unread.is_of_others("Page", &Error::new(Kind::Media)));
        // They never count as pages that nobody can read.
        assert!((0..50).all(|_| unread.may_pass_over(&other)));
        unread.read();
        unread.next_job(first);
        assert!(!asks("Four"));
        // What was opened of one profile says nothing about the next.
        unread.next_job(second);
        assert!(!asks("One") && !asks("Two") && asks("Three"));
        // One that names the profile beside its author shows that the name still stands.
        unread.next_job(first);
        assert!(!asks("One") && !unread.knows_the_profile());
        assert!(!unread.is_of_others("Two", &Error::other_author(true)));
        assert!(unread.knows_the_profile());
        assert!(!asks("Three") && !asks("Four") && !asks("Five"));
    }
}
