//! Reads the list of a profile, in one pass or two.
use super::*;

/// What a pass saw before it left the page for the posts of a new profile. It goes on
/// from the top, as after a page that was loaded anew.
#[derive(Default)]
pub struct Begun {
    pub(super) observed: PassObservations,
    pub(super) reported: Reported,
    pub(super) sequence: i64,
    pub(super) opened: HashSet<String>,
}
/// Reads the list. With a [`Begun`] in the answer it is not over: the work holds only the
/// posts so far, and this has to be called again with it.
/// `goes_on` hears before each load how many posts were seen, and how many the profile shows. Its
/// error ends the reading there. `opened`: the job did some of the posts already.
pub async fn discover(
    browser: &mut Browser,
    api: &ApiClient,
    job: &ClaimResponse,
    journal: &Journal,
    lease: &Lease,
    (begun, opened): (Option<Begun>, bool),
    goes_on: &impl AsyncFn(usize, Option<u64>) -> Result<()>,
) -> Result<(Discovery, Option<Begun>)> {
    match read_list(browser, api, job, journal, lease, (begun, opened), goes_on).await {
        Err(error) if matches!(error.kind, Kind::Grid | Kind::Navigation) => {
            // A list that cannot be read may not be there for this login.
            Err(browser.why_no_list().await.unwrap_or(error.of_the_list()))
        }
        read => read,
    }
}

/// Whether the job may end with its list open. Only the end of the first whole reading can wait for
/// another job: what is new since a list that was read to its end is known by the end of its scan.
pub(crate) fn may_leave(job: &ClaimResponse) -> bool {
    job.left_list_contract == Some(1) && job.head_sync.bootstrap_status.as_str() != "ready"
}
/// Whether a list that is cut off is gone on with later, so that its posts may be opened before.
pub fn goes_on(job: &ClaimResponse, settings: &Settings) -> bool {
    !is_full(job, settings)
}
/// Every post is seen twice.
fn is_full(job: &ClaimResponse, settings: &Settings) -> bool {
    settings.rescan || job.job_type.as_str() == "scan"
}

/// What a job wants to know of a list, and with whom it speaks about it.
pub(super) struct Reading<'a> {
    api: &'a ApiClient,
    pub(super) job: &'a ClaimResponse,
    journal: &'a Journal,
    pub(super) lease: &'a Lease,
    pub(super) settings: Settings,
    pub(super) mode: &'static str,
    pub(super) scan: ScanMode,
    /// Every post, seen twice.
    pub(super) full: bool,
    /// The posts that are done.
    pub(super) covered: HashSet<&'a str>,
    /// More posts of this profile that the server knows, whether or not their list was ever read
    /// to its end. They say only whose list it is, and not where a scan may stop.
    known: &'a [String],
    /// More posts that an earlier look at the list had found. They were opened before this one.
    pub(super) found: Vec<String>,
    /// The owner said whose profile it is.
    pub(super) told_whose: bool,
    /// The server wants its unfinished passes to begin anew.
    pub(super) restart_checkpoint: bool,
}
impl<'a> Reading<'a> {
    fn of(
        settings: Settings,
        api: &'a ApiClient,
        job: &'a ClaimResponse,
        journal: &'a Journal,
        lease: &'a Lease,
    ) -> Self {
        let full = is_full(job, &settings);
        let mode = if full {
            "full_rescan"
        } else if job.head_sync.bootstrap_status.as_str() == "ready" {
            "head"
        } else {
            "bootstrap"
        };
        Self {
            api,
            job,
            journal,
            lease,
            settings,
            mode,
            scan: if mode == "head" {
                ScanMode::NewPosts
            } else {
                ScanMode::Everything
            },
            full,
            covered: job
                .covered_posts
                .iter()
                .flatten()
                .map(String::as_str)
                .collect(),
            known: job.known_posts.as_deref().unwrap_or_default(),
            found: Vec::new(),
            told_whose: journal.told_whose(job),
            restart_checkpoint: job
                .resume_discovery
                .as_ref()
                .is_some_and(|checkpoint| checkpoint.state == ResumeDiscoveryMode::Refresh),
        }
    }

    /// The posts of before, by which the profile is known to be the same.
    pub(super) fn before(&self) -> HashSet<&str> {
        let more = self.known.iter().chain(&self.found).map(String::as_str);
        self.covered.iter().copied().chain(more).collect()
    }

    /// So many posts the lists of earlier jobs showed, if this one may leave its own.
    pub(super) fn listed_before(&self) -> usize {
        let listed = self.job.listed_posts.filter(|_| may_leave(self.job));
        listed.map_or(0, |listed| usize::try_from(listed).unwrap_or(0))
    }

    pub(super) fn asks_whose(&self) -> Result<bool> {
        self.journal.asks_whose(self.job)
    }

    pub(super) fn passes(&self) -> i64 {
        if self.full { 2 } else { 1 }
    }

    pub(super) fn is_head(&self) -> bool {
        self.mode == "head"
    }

    /// The name of the mode in the notes.
    pub(super) fn noted_mode(&self) -> &'static str {
        if self.is_head() {
            "head_sync"
        } else {
            self.mode
        }
    }

    /// Whether the posts found so far are wanted before the rest of a long list is read.
    pub(super) fn may_be_left_for_posts(&self) -> bool {
        self.mode == "bootstrap"
    }

    pub(super) async fn send(&self, batch: Batch<'_>) -> Result<DiscoveryResponse> {
        send(
            self.api,
            self.job,
            self.journal,
            &self.settings,
            self.lease,
            batch,
        )
        .await
    }

    pub(super) async fn record_short_pass(&self, payload: Value) -> Result<()> {
        record_short_pass(
            self.api,
            self.job,
            self.journal,
            &self.settings,
            self.lease,
            payload,
        )
        .await
    }

    pub(super) async fn worklist(
        &self,
        reached_end: bool,
        coverage_closed: bool,
        passes: Vec<PassClosure>,
    ) -> Result<Discovery> {
        read_worklist(
            self.api,
            self.job,
            self.lease,
            reached_end,
            coverage_closed,
            passes,
        )
        .await
    }
}

async fn read_list(
    browser: &mut Browser,
    api: &ApiClient,
    job: &ClaimResponse,
    journal: &Journal,
    lease: &Lease,
    (mut begun, opened): (Option<Begun>, bool),
    goes_on: &impl AsyncFn(usize, Option<u64>) -> Result<()>,
) -> Result<(Discovery, Option<Begun>)> {
    browser
        .pipe
        .progress(Update::Phase(Phase::Discovery))
        .await?;
    let mut reading = Reading::of(browser.settings.clone(), api, job, journal, lease);
    if begun.is_none()
        && job.resume_discovery.is_some()
        && (reading.may_be_left_for_posts()
            || (!reading.told_whose && reading.before().len() < ENOUGH_TO_KNOW))
    {
        reading.found = match worklist::read_worklist(api, job, lease, false, false, vec![]).await {
            Ok(work) => work.shortcodes,
            // The server knows of no list yet.
            Err(error) if error.kind == Kind::Conflict => Vec::new(),
            Err(error) => return Err(error),
        };
    }
    browser.pipe.trace(
        "discovery",
        "begin",
        "info",
        json!({}),
        json!({"operation":"discover","mode":reading.noted_mode()}),
        None,
    );
    if reading.may_be_left_for_posts() {
        let known = (begun.as_ref()).map_or(reading.found.len() + reading.covered.len(), |begun| {
            begun.opened.len()
        });
        // Earlier jobs may have found many more than this one saw until now. It takes over what they
        // left with the top of its list, so that is read in any case.
        let known = if begun.is_some() || job.resume_discovery.is_some() {
            known.max(reading.listed_before())
        } else {
            known
        };
        if known >= FIRST_POSTS {
            let pacing = browser.settings.action_pacing.clone();
            let loads = loads_to_new_posts(known);
            let cancel = &browser.cancellation;
            let leaves = match (may_leave(job), opened) {
                (false, _) => Leaves::Never,
                (true, false) => Leaves::OutOfReach,
                (true, true) => Leaves::ForLong,
            };
            if !pacing.list_fits(loads, leaves, cancel).await? {
                let known = worklist::known(api, job, lease, &browser.pipe).await?;
                if let Some(left) = known.left_open() {
                    return Ok((left, None));
                }
                pacing.list_fits(loads, Leaves::Never, cancel).await?;
            }
        }
    }
    let mut reached_end = false;
    let mut passes = Vec::new();
    for number in 1..=reading.passes() {
        lease.check().await?;
        let mut pass = Pass::open(&reading, browser, number, begun.take()).await?;
        if let Some(posts) = pass.read(browser, goes_on).await? {
            return Ok((posts, Some(pass.left())));
        }
        reached_end = pass.reached_end;
        passes.extend(pass.finish(browser).await?);
    }
    let work = reading
        .worklist(reached_end, passes.is_empty(), passes)
        .await?;
    publish_worklist(&work, &browser.pipe).await?;
    let left = work.scope_total.saturating_sub(work.history_terminal);
    browser
        .pipe
        .news(
            if left == 0 {
                News::NothingNew
            } else {
                News::ListRead
            },
            Some(left as u64),
            &format!("Profile list read: {left} posts to look at."),
            false,
        )
        .await?;
    Ok((work, None))
}
