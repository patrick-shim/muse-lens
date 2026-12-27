//! Bounded UI facts, separate from durable campaign and receipt authority.
use crate::error::{Error, Kind, Result};
use muselens_core::{
    contracts::{
        discovery::{PostDeferRequestReason, PostDeferRequestStage},
        jobs::ProcessingCounts,
    },
    media::AnalysisDecision,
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
    pub fn validate(&self) -> Result<()> {
        let invalid = || Error::new(Kind::Protocol);
        if muselens_core::profiles::normalize_username(&self.profile)? != self.profile {
            return Err(invalid());
        }
        let counts = [
            self.discovered,
            self.history_terminal,
            self.posts_processed,
            self.posts_deferred,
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
    },
    Post {
        shortcode: &'a str,
        deferred: bool,
    },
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
                .filter(|folder| muselens_core::profiles::validate_profile_folder(folder).is_ok())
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
                self.snapshot.scope_total = Some(total as u64);
                self.snapshot.history_terminal = history as u64;
                self.snapshot.coverage_closed = coverage_closed;
                self.snapshot.unresolved_count = unresolved_count as u64;
                self.snapshot.ownership_skipped_count = ownership_skipped.len() as u64;
                self.snapshot.ownership_skipped = ownership_skipped
                    .iter()
                    .take(MAX_VISIBLE_OWNERSHIP_SKIPS)
                    .cloned()
                    .collect();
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
mod tests {
    use super::*;

    #[test]
    fn observed_profile_total_survives_absence_and_conflicts_stay_unknown() {
        let mut progress = Progress::new("fixture_profile", None).unwrap();
        assert!(!progress.update(Update::ProfileTotal(None)).unwrap());
        progress.update(Update::ProfileTotal(Some(1234))).unwrap();
        assert_eq!(progress.snapshot().profile_total, Some(1234));
        assert!(!progress.update(Update::ProfileTotal(Some(1234))).unwrap());
        assert!(!progress.update(Update::ProfileTotal(None)).unwrap());
        assert_eq!(progress.snapshot().profile_total, Some(1234));
        progress.update(Update::ProfileTotal(Some(1235))).unwrap();
        assert_eq!(progress.snapshot().profile_total, None);
        progress.update(Update::ProfileTotal(Some(1234))).unwrap();
        assert_eq!(progress.snapshot().profile_total, None);
        let fresh = Progress::new("other_profile", None).unwrap();
        assert_eq!(fresh.snapshot().profile_total, None);
        assert!(
            progress
                .update(Update::ProfileTotal(Some(u64::MAX)))
                .is_err()
        );
    }

    #[test]
    fn confirmed_membership_skips_update_immediately_and_replay_without_double_counting() {
        let mut progress = Progress::new("fixture_profile", None).unwrap();
        progress
            .update(Update::Scope {
                total: 433,
                history: 403,
                coverage_closed: false,
                unresolved_count: 28,
                ownership_skipped: &[],
                acquisition_skipped: &[
                    AcquisitionSkip {
                        shortcode: "EarlierOne".into(),
                        stage: PostDeferRequestStage::Publication,
                        reason: PostDeferRequestReason::PublicationUnavailable,
                    },
                    AcquisitionSkip {
                        shortcode: "EarlierTwo".into(),
                        stage: PostDeferRequestStage::Publication,
                        reason: PostDeferRequestReason::PublicationUnavailable,
                    },
                ],
            })
            .unwrap();
        for index in 0..28 {
            let skip = AcquisitionSkip {
                shortcode: format!("Registered{index}"),
                stage: PostDeferRequestStage::Membership,
                reason: if index % 2 == 0 {
                    PostDeferRequestReason::MembershipUnverified
                } else {
                    PostDeferRequestReason::MembershipUnavailable
                },
            };
            assert!(
                progress
                    .update(Update::AcquisitionSkipped {
                        skip: &skip,
                        unresolved: true
                    })
                    .unwrap()
            );
            assert!(
                !progress
                    .update(Update::AcquisitionSkipped {
                        skip: &skip,
                        unresolved: true
                    })
                    .unwrap()
            );
            assert_eq!(progress.snapshot().acquisition_skipped_count, index + 3);
            assert_eq!(progress.snapshot().unresolved_count, 27 - index);
        }
        assert_eq!(progress.snapshot().scope_total, Some(433));
        progress
            .update(Update::Finished { successful: true })
            .unwrap();
        assert_eq!(
            progress.snapshot().phase,
            Phase::NeedsAttention,
            "Skip ACKs alone cannot invent coverage closure"
        );
        assert!(!progress.snapshot().coverage_closed);
    }

    #[test]
    fn acquisition_skip_totals_complete_large_profiles_and_preserve_pending_guards() {
        let mut progress = Progress::new("fixture_profile", None).unwrap();
        let skips = (0..503)
            .map(|i| AcquisitionSkip {
                shortcode: format!("Post{i}"),
                stage: PostDeferRequestStage::Carousel,
                reason: PostDeferRequestReason::CarouselIncomplete,
            })
            .collect::<Vec<_>>();
        progress
            .update(Update::Scope {
                total: 505,
                history: 2,
                coverage_closed: true,
                unresolved_count: 0,
                ownership_skipped: &[],
                acquisition_skipped: &skips,
            })
            .unwrap();
        progress
            .update(Update::Finished { successful: true })
            .unwrap();
        let snapshot = progress.snapshot();
        assert_eq!(snapshot.phase, Phase::Completed);
        assert_eq!(snapshot.acquisition_skipped_count, 503);
        assert_eq!(snapshot.acquisition_skipped.len(), 500);
        let mut pending = snapshot.clone();
        pending.pending = 1;
        assert!(!pending.is_complete());
        let mut malformed = snapshot.clone();
        malformed.acquisition_skipped[0].reason = PostDeferRequestReason::OwnershipUnverified;
        assert!(malformed.validate().is_err());
        let mut duplicate = snapshot.clone();
        duplicate.acquisition_skipped[1] = duplicate.acquisition_skipped[0].clone();
        assert!(duplicate.validate().is_err());
    }

    #[test]
    fn finite_scope_open_coverage_never_reports_completion() {
        let mut progress = Progress::new("fixture_profile", None).unwrap();
        progress
            .update(Update::Scope {
                total: 1,
                history: 0,
                coverage_closed: false,
                unresolved_count: 0,
                ownership_skipped: &[],
                acquisition_skipped: &[],
            })
            .unwrap();
        progress
            .update(Update::Post {
                shortcode: "Verified",
                deferred: false,
            })
            .unwrap();
        progress
            .update(Update::Finished { successful: true })
            .unwrap();
        assert_eq!(progress.snapshot().phase, Phase::NeedsAttention);
        assert_eq!(progress.snapshot().posts_processed, 1);
        progress
            .update(Update::Scope {
                total: 1,
                history: 0,
                coverage_closed: true,
                unresolved_count: 0,
                ownership_skipped: &[],
                acquisition_skipped: &[],
            })
            .unwrap();
        progress
            .update(Update::Finished { successful: true })
            .unwrap();
        assert_eq!(progress.snapshot().phase, Phase::Completed);
    }
    #[test]
    fn discovery_deduplicates_independent_passes_without_inventing_profile_total() {
        let mut progress = Progress::new("fixture_profile", None).unwrap();
        assert_eq!(progress.snapshot().scope_total, None);
        let codes = vec!["one".into(), "two".into()];
        progress.update(Update::Discovered(&codes)).unwrap();
        assert!(!progress.update(Update::Discovered(&codes)).unwrap());
        assert_eq!(progress.snapshot().discovered, 2);
        assert_eq!(progress.snapshot().profile_total, None);
    }

    #[test]
    fn history_scope_and_deferred_outcomes_cannot_fabricate_completion() {
        let mut progress = Progress::new("fixture_profile", None).unwrap();
        progress
            .update(Update::Scope {
                total: 3,
                history: 1,
                coverage_closed: true,
                unresolved_count: 0,
                ownership_skipped: &[],
                acquisition_skipped: &[],
            })
            .unwrap();
        progress
            .update(Update::Post {
                shortcode: "one",
                deferred: false,
            })
            .unwrap();
        progress
            .update(Update::Post {
                shortcode: "two",
                deferred: true,
            })
            .unwrap();
        progress
            .update(Update::Finished { successful: true })
            .unwrap();
        assert_eq!(progress.snapshot().phase, Phase::NeedsAttention);
        assert_eq!(progress.snapshot().posts_processed, 1);
        assert_eq!(progress.snapshot().posts_deferred, 1);
        progress
            .update(Update::Post {
                shortcode: "two",
                deferred: false,
            })
            .unwrap();
        progress
            .update(Update::Finished { successful: true })
            .unwrap();
        assert_eq!(progress.snapshot().phase, Phase::Completed);
        assert_eq!(progress.snapshot().posts_processed, 2);
    }

    #[test]
    fn analysis_is_per_asset_and_disabled_and_errors_remain_distinct() {
        let mut progress = Progress::new("fixture_profile", None).unwrap();
        for _ in 0..3 {
            progress
                .update(Update::Analysis {
                    asset_id: 1,
                    decision: AnalysisDecision::Human,
                    disabled: false,
                    had_error: false,
                })
                .unwrap();
        }
        progress
            .update(Update::Analysis {
                asset_id: 2,
                decision: AnalysisDecision::Uncertain,
                disabled: false,
                had_error: true,
            })
            .unwrap();
        progress
            .update(Update::Analysis {
                asset_id: 3,
                decision: AnalysisDecision::NoHuman,
                disabled: true,
                had_error: false,
            })
            .unwrap();
        assert_eq!(
            (
                progress.snapshot().human,
                progress.snapshot().uncertain,
                progress.snapshot().non_human,
                progress.snapshot().analysis_disabled,
                progress.snapshot().analysis_errors
            ),
            (1, 1, 0, 1, 1)
        );
        let resumed = Progress::new("fixture_profile", None).unwrap();
        assert_eq!(resumed.snapshot().human, 0);
        assert_eq!(resumed.snapshot().saved, 0);
    }

    #[test]
    fn server_counts_are_authoritative_and_pending_is_never_saved() {
        let mut progress = Progress::new("fixture_profile", None).unwrap();
        progress
            .update(Update::Scope {
                total: 0,
                history: 0,
                coverage_closed: true,
                unresolved_count: 0,
                ownership_skipped: &[],
                acquisition_skipped: &[],
            })
            .unwrap();
        progress
            .update(Update::Processing(&ProcessingCounts {
                succeeded: 2,
                filtered: 1,
                pending: 1,
                failed: 0,
                total: 4,
            }))
            .unwrap();
        progress
            .update(Update::Finished { successful: true })
            .unwrap();
        assert_eq!(progress.snapshot().phase, Phase::NeedsAttention);
        assert_eq!(progress.snapshot().saved, 2);
        assert_eq!(progress.snapshot().pending, 1);
        progress
            .update(Update::Processing(&ProcessingCounts {
                succeeded: 3,
                filtered: 1,
                pending: 0,
                failed: 0,
                total: 4,
            }))
            .unwrap();
        progress
            .update(Update::Finished { successful: true })
            .unwrap();
        assert_eq!(progress.snapshot().phase, Phase::Completed);
    }

    #[test]
    fn strict_snapshot_refuses_coercion_unknown_fields_and_impossible_counts() {
        let progress = Progress::new("fixture_profile", None).unwrap();
        let value = serde_json::to_value(progress.snapshot()).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 19);
        for (key, bad) in [
            ("human", serde_json::json!(1.0)),
            ("phase", serde_json::json!("unknown")),
            ("extra", serde_json::json!(0)),
        ] {
            let mut malformed = value.clone();
            malformed[key] = bad;
            assert!(serde_json::from_value::<Snapshot>(malformed).is_err());
        }
        let mut snapshot = progress.snapshot().clone();
        snapshot.posts_processed = 1;
        assert!(snapshot.validate().is_err());
        snapshot.posts_processed = 0;
        snapshot.analysis_errors = 1;
        assert!(snapshot.validate().is_err());
        snapshot.analysis_errors = 0;
        snapshot.phase = Phase::Completed;
        assert!(snapshot.validate().is_err());
        for key in [
            "history_terminal",
            "posts_processed",
            "posts_deferred",
            "human",
            "uncertain",
            "non_human",
            "analysis_disabled",
            "analysis_errors",
        ] {
            let mut malformed = value.clone();
            malformed[key] = serde_json::json!(u64::MAX);
            let snapshot: Snapshot = serde_json::from_value(malformed).unwrap();
            assert!(snapshot.validate().is_err());
        }
    }
}
