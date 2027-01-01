//! Bounded UI facts, separate from durable campaign and receipt authority.
use crate::base::error::{Error, Kind, Result};
use muselens_core::{
    contracts::{
        discovery::{PostDeferRequestReason, PostDeferRequestStage},
        jobs::ProcessingCounts,
    },
    photos::media::AnalysisDecision,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_COUNT: u64 = 1_000_000_000;
const MAX_VISIBLE_OWNERSHIP_SKIPS: usize = 500;

fn zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Preparing,
    Discovery,
    Posts,
    Download,
    Analysis,
    Upload,
    Verification,
    Completed,
    Stopped,
    NeedsAttention,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcquisitionSkip {
    pub shortcode: String,
    pub stage: PostDeferRequestStage,
    pub reason: PostDeferRequestReason,
}
impl AcquisitionSkip {
    pub(crate) fn validate(&self) -> Result<()> {
        use PostDeferRequestReason as R;
        use PostDeferRequestStage as S;
        if self.shortcode.is_empty()
            || self.shortcode.len() > 64
            || !self
                .shortcode
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            || !matches!(
                (self.stage, self.reason),
                (S::Navigation, R::NavigationFailed)
                    | (S::Publication, R::PublicationUnavailable)
                    | (S::Media, R::MediaUnavailable)
                    | (S::Carousel, R::CarouselIncomplete)
                    | (S::Download, R::DownloadFailed)
                    | (S::Analysis, R::AnalysisFailed)
                    | (
                        S::Membership,
                        R::MembershipUnverified | R::MembershipUnavailable
                    )
            )
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub phase: Phase,
    pub profile_total: Option<u64>,
    pub discovered: u64,
    pub scope_total: Option<u64>,
    pub coverage_closed: bool,
    pub unresolved_count: u64,
    #[serde(default, skip_serializing_if = "zero")]
    pub ownership_skipped_count: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ownership_skipped: Vec<String>,
    #[serde(default, skip_serializing_if = "zero")]
    pub acquisition_skipped_count: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acquisition_skipped: Vec<AcquisitionSkip>,
    pub history_terminal: u64,
    pub posts_processed: u64,
    pub posts_deferred: u64,
    /// Posts that a job that is one visit leaves to the next job. They are none of `scope_total`.
    #[serde(default, skip_serializing_if = "zero")]
    pub posts_left: u64,
    pub human: u64,
    pub uncertain: u64,
    pub non_human: u64,
    pub analysis_disabled: u64,
    pub analysis_errors: u64,
    pub saved: u64,
    pub filtered: u64,
    pub pending: u64,
    pub failed: u64,
}
impl Snapshot {
    /// The posts that are done, of all of them, as every screen counts them.
    pub fn posts(&self) -> Option<(u64, u64)> {
        let done = self.history_terminal
            + self.posts_processed
            + self.ownership_skipped_count
            + self.acquisition_skipped_count;
        Some((done, self.scope_total?))
    }
    /// The photos about which the person check said something. One that ended with an error is
    /// counted as uncertain, too.
    pub fn judged(&self) -> u64 {
        (self.human + self.uncertain + self.non_human).saturating_sub(self.analysis_errors)
    }
    /// So many posts failed, and in the whole job, also before a pause, no post and no photo of one
    /// was read.
    pub fn read_nothing_of(&self, posts: u64) -> bool {
        self.posts_deferred >= posts
            && self.posts_processed
                + self.ownership_skipped_count
                + self.acquisition_skipped_count
                + self.human
                + self.uncertain
                + self.non_human
                + self.analysis_disabled
                + self.analysis_errors
                + self.saved
                + self.filtered
                == 0
    }
    pub fn validate(&self) -> Result<()> {
        let invalid = || Error::new(Kind::Protocol);
        if muselens_core::names::profiles::normalize_username(&self.profile)? != self.profile {
            return Err(invalid());
        }
        let counts = [
            self.discovered,
            self.history_terminal,
            self.posts_processed,
            self.posts_deferred,
            self.posts_left,
            self.human,
            self.uncertain,
            self.non_human,
            self.analysis_disabled,
            self.analysis_errors,
            self.saved,
            self.filtered,
            self.pending,
            self.failed,
            self.unresolved_count,
            self.ownership_skipped_count,
            self.acquisition_skipped_count,
        ];
        let observed = self
            .history_terminal
            .checked_add(self.posts_processed)
            .and_then(|count| count.checked_add(self.posts_deferred))
            .and_then(|count| count.checked_add(self.ownership_skipped_count))
            .and_then(|count| count.checked_add(self.acquisition_skipped_count))
            .ok_or_else(invalid)?;
        if self.ownership_skipped.len()
            != (self.ownership_skipped_count as usize).min(MAX_VISIBLE_OWNERSHIP_SKIPS)
            || self.ownership_skipped.iter().any(|code| {
                code.is_empty()
                    || code.len() > 64
                    || !code
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
            || self.ownership_skipped.iter().collect::<BTreeSet<_>>().len()
                != self.ownership_skipped.len()
        {
            return Err(invalid());
        }
        if self.acquisition_skipped.len()
            != (self.acquisition_skipped_count as usize).min(MAX_VISIBLE_OWNERSHIP_SKIPS)
            || self.acquisition_skipped.iter().any(|skip| {
                skip.validate().is_err() || self.ownership_skipped.contains(&skip.shortcode)
            })
            || self
                .acquisition_skipped
                .iter()
                .map(|skip| &skip.shortcode)
                .collect::<BTreeSet<_>>()
                .len()
                != self.acquisition_skipped.len()
        {
            return Err(invalid());
        }
        if counts.into_iter().any(|value| value > MAX_COUNT)
            || [self.profile_total, self.scope_total]
                .into_iter()
                .flatten()
                .any(|value| value > MAX_COUNT)
            || self.analysis_errors
                > self.human + self.uncertain + self.non_human + self.analysis_disabled
            || match self.scope_total {
                Some(total) => observed
                    .checked_add(self.unresolved_count)
                    .is_none_or(|count| count > total),
                None => observed != 0 || self.unresolved_count != 0,
            }
            || (self.coverage_closed && (self.scope_total.is_none() || self.unresolved_count != 0))
            || (self.phase == Phase::Completed && !self.is_complete())
        {
            return Err(invalid());
        }
        Ok(())
    }
    fn is_complete(&self) -> bool {
        self.coverage_closed
            && self.unresolved_count == 0
            && self.scope_total.is_some_and(|total| {
                self.history_terminal
                    + self.posts_processed
                    + self.ownership_skipped_count
                    + self.acquisition_skipped_count
                    == total
            })
            && self.posts_deferred == 0
            && self.pending == 0
            && self.failed == 0
    }
}

pub enum Update<'a> {
    Phase(Phase),
    ProfileTotal(Option<u64>),
    Discovered(&'a [String]),
    Scope {
        total: i64,
        history: i64,
        coverage_closed: bool,
        unresolved_count: i64,
        ownership_skipped: &'a [String],
        acquisition_skipped: &'a [AcquisitionSkip],
        /// What the job took before, also in an earlier run. Each is passed once more, perhaps last.
        finished: &'a [String],
    },
    Post {
        shortcode: &'a str,
        deferred: bool,
    },
    /// Posts that a job that is one visit leaves to the next job. They are none of its own: the
    /// visit is complete without them, and the app counts the posts of the visit.
    Left(&'a [String]),
    AcquisitionSkipped {
        skip: &'a AcquisitionSkip,
        unresolved: bool,
    },
    Analysis {
        asset_id: u64,
        decision: AnalysisDecision,
        disabled: bool,
        had_error: bool,
    },
    Processing(&'a ProcessingCounts),
    Finished {
        successful: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct AnalysisOutcome {
    decision: AnalysisDecision,
    disabled: bool,
    had_error: bool,
}

pub struct Progress {
    snapshot: Snapshot,
    discovered: BTreeSet<String>,
    posts: BTreeMap<String, bool>,
    /// What the visit leaves to the next job, and how many posts the server counts with them.
    left: BTreeSet<String>,
    listed: Option<u64>,
    acquisition_skipped: BTreeMap<String, AcquisitionSkip>,
    analysis: BTreeMap<u64, AnalysisOutcome>,
    observed_profile_total: Option<u64>,
    conflicting_profile_total: bool,
}
impl Progress {
    pub fn new(profile: &str, folder: Option<&str>) -> Result<Self> {
        let snapshot = Snapshot {
            profile: profile.to_owned(),
            folder: folder
                .filter(|folder| {
                    muselens_core::names::profiles::validate_profile_folder(folder).is_ok()
                })
                .map(str::to_owned),
            phase: Phase::Preparing,
            profile_total: None,
            discovered: 0,
            scope_total: None,
            coverage_closed: false,
            unresolved_count: 0,
            ownership_skipped_count: 0,
            ownership_skipped: Vec::new(),
            acquisition_skipped_count: 0,
            acquisition_skipped: Vec::new(),
            history_terminal: 0,
            posts_processed: 0,
            posts_deferred: 0,
            posts_left: 0,
            human: 0,
            uncertain: 0,
            non_human: 0,
            analysis_disabled: 0,
            analysis_errors: 0,
            saved: 0,
            filtered: 0,
            pending: 0,
            failed: 0,
        };
        snapshot.validate()?;
        Ok(Self {
            snapshot,
            discovered: BTreeSet::new(),
            posts: BTreeMap::new(),
            left: BTreeSet::new(),
            listed: None,
            acquisition_skipped: BTreeMap::new(),
            analysis: BTreeMap::new(),
            observed_profile_total: None,
            conflicting_profile_total: false,
        })
    }
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    pub fn update(&mut self, update: Update<'_>) -> Result<bool> {
        let before = self.snapshot.clone();
        match update {
            Update::Phase(phase) => self.snapshot.phase = phase,
            Update::ProfileTotal(total) => {
                if total.is_some_and(|value| value > MAX_COUNT) {
                    return Err(Error::new(Kind::Protocol));
                }
                if let Some(value) = total {
                    if self
                        .observed_profile_total
                        .is_some_and(|prior| prior != value)
                    {
                        self.conflicting_profile_total = true;
                    }
                    self.observed_profile_total = Some(value);
                }
                self.snapshot.profile_total = if self.conflicting_profile_total {
                    None
                } else {
                    self.observed_profile_total
                };
            }
            Update::Discovered(shortcodes) => {
                self.discovered.extend(shortcodes.iter().cloned());
                self.snapshot.discovered = self.discovered.len() as u64;
                self.snapshot.phase = Phase::Discovery;
            }
            Update::Scope {
                total,
                history,
                coverage_closed,
                unresolved_count,
                ownership_skipped,
                acquisition_skipped,
                finished,
            } => {
                if total < 0
                    || history < 0
                    || history > total
                    || unresolved_count < 0
                    || unresolved_count > total
                    || (coverage_closed && unresolved_count != 0)
                {
                    return Err(Error::new(Kind::Protocol));
                }
                self.listed = Some(total as u64);
                self.snapshot.scope_total = self.own();
                self.snapshot.history_terminal = history as u64;
                self.snapshot.coverage_closed = coverage_closed;
                self.snapshot.unresolved_count = unresolved_count as u64;
                self.snapshot.ownership_skipped_count = ownership_skipped.len() as u64;
                self.snapshot.ownership_skipped = ownership_skipped
                    .iter()
                    .take(MAX_VISIBLE_OWNERSHIP_SKIPS)
                    .cloned()
                    .collect();
                // The server gives up a post that failed too often, and only its list says so.
                for skip in acquisition_skipped {
                    match self.posts.remove(&skip.shortcode) {
                        Some(true) => self.snapshot.posts_deferred -= 1,
                        Some(false) => self.snapshot.posts_processed -= 1,
                        None => {}
                    }
                }
                self.snapshot.acquisition_skipped_count = acquisition_skipped.len() as u64;
                self.acquisition_skipped = acquisition_skipped
                    .iter()
                    .map(|skip| (skip.shortcode.clone(), skip.clone()))
                    .collect();
                self.snapshot.acquisition_skipped = acquisition_skipped
                    .iter()
                    .take(MAX_VISIBLE_OWNERSHIP_SKIPS)
                    .cloned()
                    .collect();
                for shortcode in finished {
                    if !self.posts.contains_key(shortcode) {
                        self.posts.insert(shortcode.clone(), false);
                        self.snapshot.posts_processed += 1;
                    }
                }
                self.snapshot.phase = Phase::Posts;
            }
            Update::AcquisitionSkipped { skip, unresolved } => {
                skip.validate()?;
                if self.snapshot.scope_total.is_none()
                    || self.snapshot.ownership_skipped.contains(&skip.shortcode)
                    || self
                        .acquisition_skipped
                        .get(&skip.shortcode)
                        .is_some_and(|prior| prior != skip)
                {
                    return Err(Error::new(Kind::Protocol));
                }
                if !self.acquisition_skipped.contains_key(&skip.shortcode) {
                    if unresolved && self.snapshot.unresolved_count == 0 {
                        return Err(Error::new(Kind::Protocol));
                    }
                    if let Some(deferred) = self.posts.remove(&skip.shortcode) {
                        if deferred {
                            self.snapshot.posts_deferred -= 1;
                        } else {
                            self.snapshot.posts_processed -= 1;
                        }
                    }
                    self.acquisition_skipped
                        .insert(skip.shortcode.clone(), skip.clone());
                    self.snapshot.acquisition_skipped_count = self.acquisition_skipped.len() as u64;
                    self.snapshot.acquisition_skipped = self
                        .acquisition_skipped
                        .values()
                        .take(MAX_VISIBLE_OWNERSHIP_SKIPS)
                        .cloned()
                        .collect();
                    if unresolved {
                        self.snapshot.unresolved_count -= 1;
                    }
                }
                self.snapshot.phase = Phase::Posts;
            }
            Update::Post {
                shortcode,
                deferred,
            } => {
                if let Some(previous) = self.posts.insert(shortcode.to_owned(), deferred) {
                    if previous {
                        self.snapshot.posts_deferred -= 1;
                    } else {
                        self.snapshot.posts_processed -= 1;
                    }
                }
                if deferred {
                    self.snapshot.posts_deferred += 1;
                } else {
                    self.snapshot.posts_processed += 1;
                }
                self.snapshot.phase = Phase::Posts;
            }
            Update::Left(shortcodes) => self.leave(shortcodes),
            Update::Analysis {
                asset_id,
                decision,
                disabled,
                had_error,
            } => {
                if asset_id == 0 || asset_id > i64::MAX as u64 {
                    return Err(Error::new(Kind::Protocol));
                }
                let outcome = AnalysisOutcome {
                    decision,
                    disabled,
                    had_error,
                };
                if let Some(previous) = self.analysis.insert(asset_id, outcome) {
                    self.remove_analysis(previous);
                }
                *self.category(outcome) += 1;
                self.snapshot.analysis_errors += u64::from(had_error);
            }
            Update::Processing(counts) => {
                let values = [
                    counts.succeeded,
                    counts.filtered,
                    counts.pending,
                    counts.failed,
                    counts.total,
                ];
                if values
                    .into_iter()
                    .any(|count| count < 0 || count as u64 > MAX_COUNT)
                    || counts.succeeded + counts.filtered + counts.pending + counts.failed
                        != counts.total
                {
                    return Err(Error::new(Kind::Protocol));
                }
                self.snapshot.saved = counts.succeeded as u64;
                self.snapshot.filtered = counts.filtered as u64;
                self.snapshot.pending = counts.pending as u64;
                self.snapshot.failed = counts.failed as u64;
            }
            Update::Finished { successful } => {
                self.snapshot.phase = if successful && self.snapshot.is_complete() {
                    Phase::Completed
                } else {
                    Phase::NeedsAttention
                };
            }
        }
        self.snapshot.validate()?;
        Ok(before != self.snapshot)
    }
    fn leave(&mut self, shortcodes: &[String]) {
        for shortcode in shortcodes {
            if !self.left.insert(shortcode.clone()) {
                continue;
            }
            // Whatever it was counted as before, it is that no more.
            match self.posts.remove(shortcode) {
                Some(true) => self.snapshot.posts_deferred -= 1,
                Some(false) => self.snapshot.posts_processed -= 1,
                None => {}
            }
        }
        self.snapshot.posts_left = self.left.len() as u64;
        self.snapshot.scope_total = self.own();
    }
    /// The posts of the job without those that it leaves to the next one.
    fn own(&self) -> Option<u64> {
        Some(self.listed?.saturating_sub(self.left.len() as u64))
    }
    fn category(&mut self, outcome: AnalysisOutcome) -> &mut u64 {
        if outcome.disabled {
            &mut self.snapshot.analysis_disabled
        } else {
            match outcome.decision {
                AnalysisDecision::Human => &mut self.snapshot.human,
                AnalysisDecision::Uncertain => &mut self.snapshot.uncertain,
                AnalysisDecision::NoHuman => &mut self.snapshot.non_human,
            }
        }
    }
    fn remove_analysis(&mut self, outcome: AnalysisOutcome) {
        *self.category(outcome) -= 1;
        self.snapshot.analysis_errors -= u64::from(outcome.had_error);
    }
}

#[cfg(test)]
mod tests;
