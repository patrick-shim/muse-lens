//! Forward-only carousel ingestion with immutable report and upload bindings.
mod carousel;
mod outcome;
mod photo;
mod revalidation;
mod sealing;
mod worklist;
use super::{
    Browser, Media, PostEntry, address,
    settings::{Settings, mutation},
    slides::{End, Looks, Place, Slides, kind_of, stable_key},
};
use crate::{
    app::pipe::NativePipe,
    base::{
        error::{Error, Kind, LocalOperation, Result},
        shown::{Photo, Step, small_picture, width_of},
    },
    photos::media,
    records::journal::{Journal, PostSealExpectation, envelope},
    server::{
        api::ApiClient,
        lease::{Lease, lease_body},
    },
};
use muselens_core::base::situations::News;
use muselens_core::{
    contracts::{
        Validate,
        discovery::{
            ObservedSlide, PostInspectionResponse, PostResumeResponse, PostSealRequest,
            PostSealResponse,
        },
        jobs::ClaimResponse,
        media::UploadInitResponse,
    },
    photos::media::{AssetDescriptor, AssetKind, AssetReceiptSnapshot, ReceiptAction},
};
pub use outcome::*;
use photo::Shot;
use revalidation::*;
use sealing::*;
use serde_json::{Value, json};
use std::{cell::Cell, collections::BTreeSet, path::Path};
use tokio::sync::OnceCell;
pub(super) use worklist::*;

pub struct Work<'a> {
    pub api: &'a ApiClient,
    pub job: &'a ClaimResponse,
    pub journal: &'a Journal,
    pub lease: &'a Lease,
    pub pipe: &'a NativePipe,
    pub settings: &'a Settings,
    pub downloader: &'a media::Downloader,
    pub staging: &'a Path,
    pub user_agent: &'a OnceCell<String>,
    pub checkpoint_profile: Cell<CheckpointProfile>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CheckpointProfile {
    Pending,
    Ready,
    Failed,
}
impl Work<'_> {
    pub async fn process(&self, browser: &mut Browser, shortcode: &str) -> Result<PostOutcome> {
        self.pipe.trace_post(shortcode, None);
        self.pipe.trace(
            "carousel",
            "begin",
            "info",
            json!({}),
            json!({"phase":"post_open","operation":"open_post"}),
            None,
        );
        let initial = self.resume(shortcode).await?;
        if initial.terminal_for_job {
            let known = resumed_outcome(&initial, true);
            if known.limited {
                self.pipe
                    .event(
                        "The job has as many new posts as it may take. This one is left for the next job without opening it.",
                        false,
                    )
                    .await?;
                return Ok(known);
            }
            self.pipe
                .news(
                    News::PostKnown,
                    None,
                    "Post is already terminal on the server; original media transfer skipped.",
                    false,
                )
                .await?;
            return Ok(known);
        }
        let entry = WorklistPost::after_resume(self.job, self.settings, shortcode, &initial)?;
        let entry = match browser.open_worklist_post(entry).await {
            Ok(PostEntry::OwnershipSkipped) => {
                return Ok(PostOutcome {
                    ownership_skipped: true,
                    ..Default::default()
                });
            }
            Ok(entry) => entry,
            // A wait before the page is no failure of it.
            Err(error) if error.kind.is_before_the_page() => return Err(error),
            Err(error) => {
                self.tell_not_opened(&error).await;
                return Err(error);
            }
        };
        let published = browser.publication(shortcode).await?;
        if let Some(outcome) = self.inspect(shortcode, &published).await? {
            return Ok(outcome);
        }
        let mut taken = Taken::default();
        let mut looks = Looks::default();
        let mut attempt = 0;
        let mut renewed = false;
        loop {
            // How often the page was opened again, for whatever reason.
            let again = attempt + looks.count();
            self.pipe.trace("carousel",if again==0{"begin"}else{"retry"},"info",json!({}),json!({"attempt":attempt,"first_slide":true,"mode":if entry==super::PostEntry::ProfileLink{"profile_link"}else{"direct_worklist"}}),None);
            if again > 0 {
                self.lease
                    .wait(
                        crate::waiting::wake::retry_after(
                            self.settings.backoff,
                            self.settings.max_backoff,
                            again - 1,
                        ) * self.settings.action_pacing.factor(),
                    )
                    .await?;
            }
            // Direct entry already crossed the fresh canonical-document barrier.
            // Profile-link SPA entry and every recovery still require a restart.
            if (again > 0 || entry == super::PostEntry::ProfileLink)
                && let Err(error) = browser.restart_post_from_first(shortcode).await
            {
                let _ = self
                    .pipe
                    .event("Post browser failure: carousel_reload.", true)
                    .await;
                return Err(error);
            }
            self.pipe
                .event(
                    if again == 0 {
                        "Carousel entry committed the canonical post; traversal starts from slide one."
                    } else {
                        "Carousel recovery committed the canonical post; reconciling accepted server slides."
                    },
                    attempt > 0,
                )
                .await?;
            let resume = self.resume(shortcode).await?;
            if resume.terminal_for_job {
                for slide in &resume.slides {
                    taken.had(&slide.stable_key);
                }
                return Ok(taken.outcome(resumed_outcome(&resume, false)));
            }
            match self
                .carousel(
                    browser,
                    (shortcode, &published),
                    &resume,
                    &mut looks,
                    &mut taken,
                )
                .await
            {
                Ok(End::Whole) => return Ok(taken.outcome(PostOutcome::default())),
                Ok(End::Again(why)) => {
                    self.pipe
                        .event(
                            &format!("Reading the post again from slide one: {why}."),
                            true,
                        )
                        .await?;
                }
                Err(error) if error.is_expired_photo_address() && !renewed => {
                    self.pipe
                        .event(
                            "The address of the photo is out of date; opening the post again for a new one.",
                            true,
                        )
                        .await?;
                    renewed = true;
                    attempt += 1;
                }
                Err(error)
                    if matches!(error.kind, Kind::Media | Kind::PipeTimeout)
                        && attempt < self.settings.media_retries =>
                {
                    self.pipe.event("Carousel observation was interrupted; recovering from slide one through an exact-page reload.",true).await?;
                    attempt += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }
    async fn tell_not_opened(&self, error: &Error) {
        self.pipe.trace(
            "navigation",
            "fail",
            "warning",
            json!({}),
            json!({"phase":"post_open","kind":crate::base::trace::kind(error.kind)}),
            None,
        );
        let kind = match error.kind {
            Kind::Protocol => "protocol",
            Kind::Validation => "validation",
            Kind::Conflict => "conflict",
            Kind::Navigation => "navigation",
            Kind::Grid => "grid",
            Kind::EmptyDocument => "empty_document",
            Kind::PipeTimeout => "pipe_timeout",
            Kind::Pipe => "pipe",
            Kind::LeaseLost => "lease_lost",
            Kind::Cancelled => "cancelled",
            Kind::Stopped => "stopped",
            Kind::Login => "login",
            Kind::Restriction => "restriction",
            Kind::RateLimited => "rate_limited",
            _ => "other",
        };
        let _ = self
            .pipe
            .event(&format!("Post browser failure kind: {kind}."), true)
            .await;
        let _ = self
            .pipe
            .event("Post browser failure: post_open.", true)
            .await;
    }
    /// Tells the server when the post was published. It answers an outcome if the post is not
    /// for this job.
    async fn inspect(&self, shortcode: &str, published: &str) -> Result<Option<PostOutcome>> {
        let after_cutoff = publication_after_cutoff(self.job, published)?;
        let mut body = lease_body(self.job);
        body["published_at_utc"] = json!(published);
        body["observed_at"] =
            json!(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true));
        let receipt = envelope(self.job.job_id, Some(shortcode), None, &body)?;
        let inspected: PostInspectionResponse = self
            .api
            .mutation(
                &mutation(
                    self.journal,
                    self.job,
                    self.settings,
                    "post.inspect",
                    &receipt,
                )
                .guarded(self.lease),
                &format!("/api/v1/jobs/{}/posts/{shortcode}/inspect", self.job.job_id),
                &body,
                false,
                |value| bound_post(value, shortcode),
            )
            .await?;
        if inspected.shortcode != shortcode {
            return Err(Error::new(Kind::Protocol));
        }
        if after_cutoff && inspected.date_action.as_str() != "outside_window" {
            return Err(Error::new(Kind::Protocol));
        }
        if inspected.date_action.as_str() != "process" {
            return Ok(Some(PostOutcome {
                outside: inspected.date_action.as_str() == "outside_window",
                limited: inspected.date_action.as_str() == "deferred_limit",
                ..Default::default()
            }));
        }
        Ok(None)
    }
}
#[cfg(all(test, unix))]
mod seal_tests;
#[cfg(all(test, unix))]
mod tests;
