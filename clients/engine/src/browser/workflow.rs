//! Forward-only carousel ingestion with immutable report and upload bindings.
use super::{Browser, Media, PostEntry, discovery::mutation, settings::Settings};
use crate::{
    api::ApiClient,
    error::{CarouselHistoryReason, Error, Kind, LocalOperation, Result},
    journal::{Journal, PostSealExpectation, envelope},
    lease::{Lease, lease_body},
    media,
    pipe::NativePipe,
    shown::{Photo, Step, small_picture},
};
use muselens_core::situations::News;
use muselens_core::{
    contracts::{
        Validate,
        discovery::{
            ObservedSlide, PostInspectionResponse, PostResumeResponse, PostSealRequest,
            PostSealResponse, ResumeSlide,
        },
        jobs::ClaimResponse,
        media::UploadInitResponse,
    },
    media::{AssetDescriptor, AssetKind, AssetReceiptSnapshot, ReceiptAction},
};
use serde_json::{Value, json};
use std::{cell::Cell, collections::BTreeSet, path::Path};
use tokio::sync::OnceCell;
#[derive(Default)]
pub struct PostOutcome {
    pub uploaded: u64,
    pub reused: u64,
    pub videos: u64,
    pub deferred: bool,
    pub outside: bool,
    pub limited: bool,
    pub without_navigation: bool,
    pub ownership_skipped: bool,
    pub acquisition_skipped: bool,
}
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
fn publication_after_cutoff(job: &ClaimResponse, published: &str) -> Result<bool> {
    let cutoff = job
        .scope
        .as_ref()
        .filter(|scope| scope.version == 1)
        .ok_or_else(|| Error::new(Kind::Protocol))?
        .published_at_or_before
        .utc();
    Ok(chrono::DateTime::parse_from_rfc3339(published)
        .map_err(|_| Error::new(Kind::Publication))?
        .with_timezone(&chrono::Utc)
        > cutoff)
}
/// Issued only for this member after the authenticated, fenced resume response
/// has passed its exact shortcode binding. It grants entry, never media ownership.
pub(super) struct WorklistPost<'a> {
    shortcode: &'a str,
    profile: &'a str,
    ownership_skip_eligible: bool,
}
impl<'a> WorklistPost<'a> {
    fn after_resume(
        job: &'a ClaimResponse,
        settings: &Settings,
        shortcode: &'a str,
        resume: &PostResumeResponse,
    ) -> Result<Self> {
        if resume.shortcode != shortcode
            || resume.terminal_for_job
            || job.profile.username != settings.profile
        {
            return Err(Error::new(Kind::Validation));
        }
        Ok(Self {
            shortcode,
            profile: &job.profile.username,
            ownership_skip_eligible: resume.ownership_skip_eligible == Some(true),
        })
    }
    pub(super) fn shortcode(&self) -> &str {
        self.shortcode
    }
    pub(super) fn profile(&self) -> &str {
        self.profile
    }
    pub(super) fn ownership_skip_eligible(&self) -> bool {
        self.ownership_skip_eligible
    }
    #[cfg(all(test, unix))]
    pub(super) fn fixture(shortcode: &'a str, profile: &'a str) -> Self {
        Self {
            shortcode,
            profile,
            ownership_skip_eligible: false,
        }
    }
    #[cfg(all(test, unix))]
    pub(super) fn ownership_skip_fixture(shortcode: &'a str, profile: &'a str) -> Self {
        Self {
            ownership_skip_eligible: true,
            ..Self::fixture(shortcode, profile)
        }
    }
}
impl Work<'_> {
    async fn resume(&self, shortcode: &str) -> Result<PostResumeResponse> {
        self.lease.check().await?;
        let mut body = lease_body(self.job);
        if matches!(self.job.post_skip_contract, Some(1 | 2)) {
            body["post_skips"] = json!(true);
        }
        let receipt = envelope(self.job.job_id, Some(shortcode), None, &body)?;
        let result: PostResumeResponse = self
            .api
            .mutation(
                &mutation(
                    self.journal,
                    self.job,
                    self.settings,
                    "post.resume",
                    &receipt,
                )
                .guarded(self.lease),
                &format!("/api/v1/jobs/{}/posts/{shortcode}/resume", self.job.job_id),
                &body,
                false,
                |value| bound_post(value, shortcode),
            )
            .await?;
        if result.shortcode != shortcode
            || result.acquisition_skipped == Some(false)
            || (!matches!(self.job.post_skip_contract, Some(1 | 2))
                && (result.acquisition_skipped.is_some()
                    || result.skip_stage.is_some()
                    || result.skip_reason.is_some()))
            || (result.acquisition_skipped.is_none()
                && (result.skip_stage.is_some() || result.skip_reason.is_some()))
        {
            return Err(Error::new(Kind::Protocol));
        }
        if result.acquisition_skipped == Some(true) {
            if !result.terminal_for_job {
                return Err(Error::new(Kind::Protocol));
            }
            crate::progress::AcquisitionSkip {
                shortcode: result.shortcode.clone(),
                stage: result
                    .skip_stage
                    .ok_or_else(|| Error::new(Kind::Protocol))?,
                reason: result
                    .skip_reason
                    .ok_or_else(|| Error::new(Kind::Protocol))?,
            }
            .validate()?;
            if result.skip_stage
                == Some(muselens_core::contracts::discovery::PostDeferRequestStage::Membership)
                && self.job.post_skip_contract != Some(2)
            {
                return Err(Error::new(Kind::Protocol));
            }
        }
        Ok(result)
    }
    pub async fn check_unresolved_ownership(
        &self,
        browser: &mut Browser,
        shortcode: &str,
    ) -> Result<bool> {
        self.lease.check().await?;
        self.pipe.trace_post(shortcode, None);
        browser.check_unresolved_ownership(shortcode).await
    }
    pub async fn check_unresolved_membership(
        &self,
        browser: &mut Browser,
        shortcode: &str,
    ) -> Result<Option<&'static str>> {
        if self.job.post_skip_contract != Some(2) {
            return Err(Error::new(Kind::Protocol));
        }
        self.lease.check().await?;
        self.pipe.trace_post(shortcode, None);
        self.ensure_checkpoint_profile(browser).await?;
        browser.check_unresolved_membership(shortcode).await
    }

    async fn ensure_checkpoint_profile(&self, browser: &mut Browser) -> Result<()> {
        if self.job.profile.username != self.settings.profile {
            return Err(Error::new(Kind::Validation));
        }
        match self.checkpoint_profile.get() {
            CheckpointProfile::Pending => {
                // Establish a document only when fenced work needs the browser.
                // Any refusal ends this initialization without another attempt.
                self.checkpoint_profile.set(CheckpointProfile::Failed);
                browser
                    .navigate(&format!(
                        "https://www.instagram.com/{}/",
                        self.job.profile.username
                    ))
                    .await?;
                self.checkpoint_profile.set(CheckpointProfile::Ready);
            }
            CheckpointProfile::Failed => return Err(Error::new(Kind::Navigation)),
            CheckpointProfile::Ready => {}
        }
        Ok(())
    }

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
            self.pipe
                .news(
                    News::PostKnown,
                    None,
                    "Post is already terminal on the server; original media transfer skipped.",
                    false,
                )
                .await?;
            return Ok(resumed_outcome(&initial, true));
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
            Err(error) if error.kind == Kind::PaceWait => return Err(error),
            Err(error) => {
                self.pipe.trace(
                    "navigation",
                    "fail",
                    "warning",
                    json!({}),
                    json!({"phase":"post_open","kind":crate::trace::kind(error.kind)}),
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
                return Err(error);
            }
        };
        let published = browser.publication(shortcode).await?;
        let after_cutoff = publication_after_cutoff(self.job, &published)?;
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
            return Ok(PostOutcome {
                outside: inspected.date_action.as_str() == "outside_window",
                limited: inspected.date_action.as_str() == "deferred_limit",
                ..Default::default()
            });
        }
        let mut uploaded = BTreeSet::new();
        let mut videos = BTreeSet::new();
        let mut reused = BTreeSet::new();
        for attempt in 0..=self.settings.media_retries {
            self.pipe.trace("carousel",if attempt==0{"begin"}else{"retry"},"info",json!({}),json!({"attempt":attempt,"first_slide":true,"mode":if entry==super::PostEntry::ProfileLink{"profile_link"}else{"direct_worklist"}}),None);
            if attempt > 0 {
                self.lease
                    .wait(
                        crate::wake::retry_after(
                            self.settings.backoff,
                            self.settings.max_backoff,
                            attempt - 1,
                        ) * self.settings.action_pacing.factor(),
                    )
                    .await?;
            }
            // Direct entry already crossed the fresh canonical-document barrier.
            // Profile-link SPA entry and every recovery still require a restart.
            if (attempt > 0 || entry == super::PostEntry::ProfileLink)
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
                    if attempt == 0 {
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
                    if !uploaded.contains(&slide.stable_key) && !videos.contains(&slide.stable_key)
                    {
                        reused.insert(slide.stable_key.clone());
                    }
                }
                return Ok(PostOutcome {
                    uploaded: uploaded.len() as u64,
                    reused: reused.len() as u64,
                    videos: videos.len() as u64,
                    ..resumed_outcome(&resume, false)
                });
            }
            match self
                .carousel(
                    browser,
                    (shortcode, &published),
                    &resume,
                    &mut uploaded,
                    &mut videos,
                    &mut reused,
                )
                .await
            {
                Ok(()) => {
                    return Ok(PostOutcome {
                        uploaded: uploaded.len() as u64,
                        reused: reused.len() as u64,
                        videos: videos.len() as u64,
                        ..Default::default()
                    });
                }
                Err(error)
                    if matches!(error.kind, Kind::Media | Kind::PipeTimeout)
                        && attempt < self.settings.media_retries =>
                {
                    self.pipe.event("Carousel observation was interrupted; recovering from slide one through an exact-page reload.",true).await?;
                }
                Err(error) => return Err(error),
            }
        }
        Err(Error::new(Kind::Media))
    }
    async fn carousel(
        &self,
        browser: &mut Browser,
        (shortcode, published): (&str, &str),
        resume: &PostResumeResponse,
        uploaded: &mut BTreeSet<String>,
        videos: &mut BTreeSet<String>,
        reused: &mut BTreeSet<String>,
    ) -> Result<()> {
        let mut previous: Option<String> = None;
        let mut pending: Option<Media> = None;
        // Every invocation, including initial entry, begins only after the
        // canonical fresh-page barrier; a profile-link SPA route is insufficient.
        let mut observed = Vec::new();
        for index in 1..=self.settings.max_slides {
            self.pipe.trace_post(shortcode, Some(index as u64));
            self.lease
                .progress(json!({"phase":"carousel_ingest","slide":index}))
                .await?;
            let from_lookahead = pending.is_some();
            let item = if let Some(pending) = pending.take() {
                pending
            } else {
                match browser.media(shortcode, previous.as_deref()).await {
                    Ok(item) => item,
                    Err(error) if error.kind == Kind::PaceWait => return Err(error),
                    Err(error) => {
                        self.pipe.trace("carousel","fail","warning",json!({}),json!({"phase":"carousel_ingest","reason":"carousel_current_media","kind":crate::trace::kind(error.kind)}),None);
                        let _ = self
                            .pipe
                            .event("Post browser failure: carousel_current_media.", true)
                            .await;
                        return Err(error);
                    }
                }
            };
            let stable = format!("instagram:{shortcode}:{index:04}");
            // A missing control at a known nonfinal ordinal is an observation
            // gap. Only a fresh matching observation can authorize Next.
            let require_next = if !item.next
                && index < self.settings.max_slides
                && history_expects_next(resume, index)
            {
                match canonical_carousel_slide(resume, index, &stable) {
                    // A stale lookahead kind must go through ordinary fresh
                    // revalidation before it can be compared against history.
                    Ok(history) => history.is_some_and(|slide| slide.kind.as_str() == item.kind),
                    Err(error) => {
                        self.pipe.event(&error.diagnostic(), true).await?;
                        return Err(error);
                    }
                }
            } else {
                false
            };
            let item = if from_lookahead || require_next {
                revalidate_slide(browser, shortcode, &item, require_next).await?
            } else {
                item
            };
            self.pipe.trace("carousel","observe","info",json!({}),json!({"phase":"media_readiness","kind":item.kind,"next":item.next,"first_slide":index==1,"final_slide":!item.next,"observed_slides":observed.len(),"signature_equal":previous.as_deref().is_some_and(|prior|super::scripts::equivalent(prior,&item.signature)),"raw_signature_equal":previous.as_deref().is_some_and(|prior|prior==item.signature)}),None);
            let existing = resume
                .slides
                .iter()
                .find(|slide| slide.slide_index == index as i64);
            if let Err(error) =
                validate_carousel_history(resume, &item, index, self.settings.max_slides, &stable)
            {
                self.pipe.event(&error.diagnostic(), true).await?;
                return Err(error);
            }
            if item.next {
                browser.dwell(self.settings.carousel_delay).await?;
                self.pipe.trace(
                    "carousel",
                    "begin",
                    "info",
                    json!({}),
                    json!({"operation":"next","phase":"advance"}),
                    None,
                );
                let result = match browser.next(shortcode, &item.signature).await {
                    Ok(result) => result,
                    Err(error) if error.kind == Kind::PaceWait => return Err(error),
                    Err(error) => {
                        self.pipe.trace("carousel","fail","warning",json!({}),json!({"operation":"next","phase":"advance","reason":"carousel_next_request","kind":crate::trace::kind(error.kind)}),None);
                        let _ = self
                            .pipe
                            .event("Post browser failure: carousel_next_request.", true)
                            .await;
                        return Err(error);
                    }
                };
                self.pipe.trace("carousel","end","info",json!({}),json!({"operation":"next","phase":"advanced","reason":crate::trace::reason(&result)}),None);
                if result != "clicked" {
                    let reason = match result.as_str() {
                        "already_changed" => "already_changed",
                        "missing" => "missing",
                        "ambiguous" => "ambiguous",
                        "wrong_page" => "wrong_page",
                        "wrong_owner" => "wrong_owner",
                        _ => "unclassified",
                    };
                    let _ = self.pipe.event(&format!("Post browser failure: carousel_next; reason={reason}; slide={index}."), true).await;
                    return Err(Error::new(
                        if matches!(result.as_str(), "wrong_page" | "wrong_owner") {
                            Kind::Validation
                        } else {
                            Kind::Media
                        },
                    )
                    .at_local_operation(LocalOperation::MediaObservation));
                }
                previous = Some(item.signature.clone());
                pending = Some(match browser.media(shortcode, previous.as_deref()).await {
                    Ok(item) => item,
                    Err(error) if error.kind == Kind::PaceWait => return Err(error),
                    Err(error) => {
                        self.pipe.trace("carousel","fail","warning",json!({}),json!({"phase":"carousel_ingest","reason":"carousel_lookahead_media","kind":crate::trace::kind(error.kind)}),None);
                        let _ = self
                            .pipe
                            .event("Post browser failure: carousel_lookahead_media.", true)
                            .await;
                        return Err(error);
                    }
                });
            }
            if existing.is_some_and(|s| s.state.as_str() != "redeclare") {
                self.pipe.trace(
                    "carousel",
                    "decision",
                    "info",
                    json!({}),
                    json!({"phase":"reuse","outcome":"reused"}),
                    None,
                );
                if !uploaded.contains(&stable) && !videos.contains(&stable) {
                    reused.insert(stable.clone());
                }
                self.pipe
                    .news(
                        News::PhotoKnown,
                        Some(index as u64),
                        &format!("Slide {index}: server resume accepted; transfer skipped."),
                        false,
                    )
                    .await?;
            } else {
                let mut descriptor = AssetDescriptor {
                    post_shortcode: shortcode.to_owned(),
                    slide_index: index as u32,
                    stable_key: stable.clone(),
                    provider_media_id: None,
                    kind: if item.kind == "photo" {
                        AssetKind::Photo
                    } else {
                        AssetKind::Video
                    },
                    declared_byte_size: None,
                    declared_content_type: None,
                    file_suffix: None,
                    source_url_sha256: None,
                    source_host: None,
                    source_path: None,
                    observed_at: chrono::Utc::now()
                        .to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
                    carousel_complete: !item.next,
                    expected_assets: if item.next { None } else { Some(index as u32) },
                };
                if item.kind == "video" {
                    if !item.next {
                        revalidate(browser, shortcode, &item).await?;
                    }
                    let initialized = self.initialize(&descriptor, None).await?;
                    if !matches!(
                        initialized.disposition.as_str(),
                        "video_skipped" | "already_terminal"
                    ) {
                        return Err(Error::new(Kind::Protocol));
                    }
                    videos.insert(stable.clone());
                    self.pipe
                    .news(News::Video,Some(index as u64),
                        &format!(
                            "Slide {index}: video observed and skipped; no video bytes uploaded."
                        ),
                        false,
                    )
                    .await?;
                } else {
                    self.pipe
                        .progress(crate::progress::Update::Phase(
                            crate::progress::Phase::Download,
                        ))
                        .await?;
                    self.pipe
                        .event(
                            &format!("Slide {index}: downloading the displayed original photo."),
                            false,
                        )
                        .await?;
                    self.pipe
                        .show_photo(
                            &Photo::of(&descriptor, Step::Downloading).with_posted(published),
                        )
                        .await;
                    let fetched = self
                        .downloader
                        .fetch(
                            item.url.as_deref().ok_or_else(|| {
                                Error::new(Kind::Validation)
                                    .at_local_operation(LocalOperation::PhotoDownload)
                            })?,
                            self.user_agent
                                .get_or_try_init(|| browser.evaluate("navigator.userAgent"))
                                .await?,
                            self.staging,
                            self.settings,
                            self.lease,
                        )
                        .await?;
                    self.pipe
                        .event(
                            &format!(
                                "Slide {index}: download complete ({} bytes).",
                                fetched.identity.byte_size
                            ),
                            false,
                        )
                        .await?;
                    let picture = small_picture(fetched.bytes.clone()).await;
                    self.pipe
                        .show_photo(
                            &Photo::of(&descriptor, Step::Downloading).with_picture(picture),
                        )
                        .await;
                    if !item.next {
                        revalidate(browser, shortcode, &item).await?;
                    }
                    descriptor.declared_byte_size = Some(fetched.identity.byte_size);
                    descriptor.declared_content_type = Some(fetched.mime.clone());
                    descriptor.file_suffix = Some(fetched.suffix.clone());
                    descriptor.source_url_sha256 = Some(fetched.source_hash.clone());
                    descriptor.source_host = Some(fetched.host.clone());
                    descriptor.source_path = Some(fetched.source_path.clone());
                    descriptor.validate().map_err(|error| {
                        Error::from(error).at_local_operation(LocalOperation::OriginalValidation)
                    })?;
                    let receipt = media::process(
                        media::PhotoProcessing {
                            api: self.api,
                            job: self.job,
                            journal: self.journal,
                            lease: self.lease,
                            pipe: self.pipe,
                            settings: self.settings,
                        },
                        &descriptor,
                        &fetched,
                    )
                    .await?;
                    if receipt.action == ReceiptAction::Complete {
                        reused.insert(stable.clone());
                    } else if receipt.action == ReceiptAction::Upload {
                        let initialized = self.initialize(&descriptor, Some(&receipt)).await?;
                        if initialized.asset_id != receipt.asset_id as i64
                            || receipt.upload_id.as_ref().is_some_and(|id| {
                                initialized
                                    .upload_id
                                    .as_ref()
                                    .is_none_or(|u| u.to_string() != *id)
                            })
                        {
                            return Err(Error::new(Kind::Protocol));
                        }
                        if initialized.disposition.as_str() == "upload_required" {
                            self.pipe
                                .progress(crate::progress::Update::Phase(
                                    crate::progress::Phase::Upload,
                                ))
                                .await?;
                            let upload = initialized
                                .upload_id
                                .ok_or_else(|| Error::new(Kind::Protocol))?;
                            if initialized.upload_url.as_deref()
                                != Some(&format!("/api/v1/uploads/{upload}/content"))
                                || initialized.max_bytes < fetched.identity.byte_size as i64
                            {
                                return Err(Error::new(Kind::Protocol));
                            }
                            let upload_body = json!({"upload_id":upload,"job_id":self.job.job_id,"run_id":self.job.run_id,"content_length":fetched.identity.byte_size,"content_type":fetched.mime,"client_sha256":fetched.identity.sha256});
                            let policy = mutation(
                                self.journal,
                                self.job,
                                self.settings,
                                "upload.content",
                                &upload_body,
                            )
                            .guarded(self.lease);
                            self.pipe
                                .event(
                                    &format!(
                                        "Slide {index}: uploading original bytes to the server."
                                    ),
                                    false,
                                )
                                .await?;
                            self.pipe
                                .show_photo(&Photo::of(&descriptor, Step::Sending))
                                .await;
                            let ack = self
                                .api
                                .upload(
                                    &policy,
                                    upload,
                                    self.job,
                                    fetched.bytes.clone(),
                                    &fetched.mime,
                                    &fetched.identity,
                                )
                                .await?;
                            if ack["sha512"] != fetched.identity.sha512
                                || ack["blake3"] != fetched.identity.blake3
                            {
                                return Err(Error::new(Kind::Protocol));
                            }
                            fetched.verify()?;
                            uploaded.insert(stable.clone());
                            self.pipe.news(News::PhotoSent,Some(index as u64),&format!("Slide {index}: server accepted upload; archive verification remains pending."),false).await?;
                            self.pipe
                                .show_photo(
                                    &Photo::of(&descriptor, Step::Sent)
                                        .with_sha256(&fetched.identity.sha256),
                                )
                                .await;
                        } else if matches!(
                            initialized.disposition.as_str(),
                            "already_staged" | "already_terminal"
                        ) {
                            self.pipe
                                .show_photo(&Photo::of(&descriptor, Step::Kept))
                                .await;
                            reused.insert(stable.clone());
                        } else {
                            return Err(Error::new(Kind::Protocol));
                        }
                    } else {
                        return Err(Error::new(Kind::Protocol));
                    }
                }
            }
            observed.push(ObservedSlide {
                slide_index: index as i64,
                stable_key: stable,
                kind: if item.kind == "photo" {
                    AssetKind::Photo
                } else {
                    AssetKind::Video
                },
            });
            if !item.next {
                // Analysis/upload may have taken time. Every path, including
                // accepted-only reuse and video, proves the same final no-Next
                // observation immediately before declaring current-job closure.
                revalidate(browser, shortcode, &item).await?;
                self.seal(shortcode, resume.post_id, &observed).await?;
                return Ok(());
            }
        }
        Err(Error::new(Kind::Media))
    }
    async fn seal(&self, shortcode: &str, post_id: i64, slides: &[ObservedSlide]) -> Result<()> {
        self.pipe.trace("carousel","begin","info",json!({"shortcode":shortcode}),json!({"phase":"finality","operation":"post.seal","observed_slides":slides.len(),"final_slide":true}),None);
        let result = async {
            self.lease.check().await?;
            if slides.is_empty() || slides.len() > self.settings.max_slides {
                return Err(Error::new(Kind::Validation));
            }
            let mut body = lease_body(self.job);
            body["slides"] = serde_json::to_value(slides).map_err(crate::error::protocol)?;
            PostSealRequest::decode(body.clone())?;
            let receipt = envelope(self.job.job_id, Some(shortcode), None, &body)?;
            self.api
                .mutation(
                    &mutation(self.journal, self.job, self.settings, "post.seal", &receipt)
                        .guarded(self.lease)
                        .expect_post_seal(PostSealExpectation {
                            post_id,
                            shortcode: shortcode.to_owned(),
                            expected_assets: slides.len() as i64,
                        }),
                    &format!("/api/v1/jobs/{}/posts/{shortcode}/seal", self.job.job_id),
                    &body,
                    false,
                    crate::api::typed::<PostSealResponse>,
                )
                .await?;
            Ok(())
        };
        let result = result.await;
        self.pipe.trace("carousel",if result.is_ok(){"end"}else{"fail"},if result.is_ok(){"info"}else{"warning"},json!({"shortcode":shortcode}),json!({"phase":"finality","operation":"post.seal","outcome":if result.is_ok(){"accepted"}else{"failed"},"observed_slides":slides.len()}),None);
        result.map_err(|error: Error| error.at_local_operation(LocalOperation::CarouselSeal))
    }
    async fn initialize(
        &self,
        descriptor: &AssetDescriptor,
        binding: Option<&AssetReceiptSnapshot>,
    ) -> Result<UploadInitResponse> {
        if descriptor.kind == AssetKind::Photo
            && binding.is_none_or(|receipt| receipt.report_id.is_none())
        {
            return Err(
                Error::new(Kind::Protocol).at_local_operation(LocalOperation::ImageAnalysis)
            );
        }
        self.lease.check().await?;
        descriptor.validate().map_err(|error| {
            Error::from(error).at_local_operation(LocalOperation::OriginalValidation)
        })?;
        let mut body = serde_json::to_value(descriptor).map_err(crate::error::protocol)?;
        for (key, value) in lease_body(self.job)
            .as_object()
            .ok_or_else(|| Error::new(Kind::Protocol))?
        {
            body[key] = value.clone();
        }
        body["receipt_id"] = binding.map_or(Value::Null, |b| json!(b.receipt_id));
        body["report_id"] = binding.map_or(Value::Null, |b| json!(b.report_id));
        let request = envelope(self.job.job_id, None, None, &body)?;
        let initialized: UploadInitResponse = self
            .api
            .mutation(
                &mutation(
                    self.journal,
                    self.job,
                    self.settings,
                    "upload.initialize",
                    &request,
                )
                .guarded(self.lease),
                &format!("/api/v1/jobs/{}/uploads/init", self.job.job_id),
                &body,
                false,
                |value| accept_initialization(value, descriptor, binding),
            )
            .await?;
        Ok(initialized)
    }
}
fn bound_post<T: muselens_core::contracts::Validate>(
    value: Option<Value>,
    shortcode: &str,
) -> Result<T> {
    let value = crate::api::required(value)?;
    if value["shortcode"] != shortcode {
        return Err(Error::new(Kind::Protocol));
    }
    T::decode(value).map_err(Into::into)
}
fn accept_initialization(
    value: Option<Value>,
    descriptor: &AssetDescriptor,
    binding: Option<&AssetReceiptSnapshot>,
) -> Result<UploadInitResponse> {
    let result: UploadInitResponse = crate::api::typed(value)?;
    if result.descriptor_sha256 != muselens_core::canonical::sha256(descriptor)?
        || binding.is_some_and(|receipt| {
            result.asset_id != receipt.asset_id as i64
                || receipt.upload_id.as_ref().is_some_and(|id| {
                    result
                        .upload_id
                        .as_ref()
                        .is_none_or(|u| u.to_string() != *id)
                })
        })
    {
        return Err(Error::new(Kind::Protocol));
    }
    let disposition = result.disposition.as_str();
    if descriptor.kind == AssetKind::Video {
        if !matches!(disposition, "video_skipped" | "already_terminal") {
            return Err(Error::new(Kind::Protocol));
        }
    } else {
        if !matches!(
            disposition,
            "upload_required" | "already_staged" | "already_terminal"
        ) {
            return Err(Error::new(Kind::Protocol));
        }
        if disposition == "upload_required" {
            let id = result.upload_id.ok_or_else(|| Error::new(Kind::Protocol))?;
            if result.upload_url.as_deref() != Some(&format!("/api/v1/uploads/{id}/content"))
                || descriptor
                    .declared_byte_size
                    .is_some_and(|size| size > result.max_bytes as u64)
            {
                return Err(Error::new(Kind::Protocol));
            }
        }
    }
    Ok(result)
}
fn history_expects_next(resume: &PostResumeResponse, index: usize) -> bool {
    let index = index as i64;
    if resume.carousel_complete {
        resume.expected_assets.is_some_and(|count| index < count)
    } else {
        resume.slides.iter().any(|slide| slide.slide_index > index)
    }
}

fn canonical_carousel_slide<'a>(
    resume: &'a PostResumeResponse,
    index: usize,
    stable: &str,
) -> Result<Option<&'a ResumeSlide>> {
    let mut history_at_ordinal = resume
        .slides
        .iter()
        .filter(|slide| slide.slide_index == index as i64);
    let historical = history_at_ordinal.next();
    if history_at_ordinal.next().is_some()
        || historical.is_some_and(|slide| slide.stable_key != stable)
    {
        return Err(carousel_history_error(
            resume,
            index,
            CarouselHistoryReason::OrdinalKey,
        ));
    }
    Ok(historical)
}

fn validate_carousel_history(
    resume: &PostResumeResponse,
    item: &Media,
    index: usize,
    max_slides: usize,
    stable: &str,
) -> Result<()> {
    if item.next && index == max_slides {
        return Err(carousel_history_error(
            resume,
            index,
            CarouselHistoryReason::SafetyLimit,
        ));
    }
    let historical = canonical_carousel_slide(resume, index, stable)?;
    let reason = if historical.is_some_and(|slide| slide.kind.as_str() != item.kind) {
        CarouselHistoryReason::KindIdentity
    } else if !item.next
        && resume
            .slides
            .iter()
            .any(|slide| slide.slide_index > index as i64)
    {
        CarouselHistoryReason::EarlyFinal
    } else if resume.carousel_complete
        && resume
            .expected_assets
            .is_some_and(|count| index as i64 > count || (index as i64 == count) == item.next)
    {
        CarouselHistoryReason::CompletedCount
    } else {
        return Ok(());
    };
    Err(carousel_history_error(resume, index, reason))
}

fn carousel_history_error(
    resume: &PostResumeResponse,
    index: usize,
    reason: CarouselHistoryReason,
) -> Error {
    Error::new(Kind::Validation).at_carousel_history(
        reason,
        index,
        resume.slides.len(),
        resume
            .slides
            .iter()
            .map(|slide| slide.slide_index)
            .max()
            .unwrap_or(0),
        resume.expected_assets,
    )
}
async fn revalidate(browser: &mut Browser, shortcode: &str, expected: &Media) -> Result<Media> {
    revalidate_slide(browser, shortcode, expected, false).await
}

async fn revalidate_slide(
    browser: &mut Browser,
    shortcode: &str,
    expected: &Media,
    require_next: bool,
) -> Result<Media> {
    let actual = match browser.media(shortcode, None).await {
        Ok(actual) => actual,
        Err(error) => {
            browser.pipe.trace("carousel","fail","warning",json!({"shortcode":shortcode}),json!({"phase":"carousel_revalidation","reason":"carousel_revalidation","kind":crate::trace::kind(error.kind)}),None);
            let _ = browser
                .pipe
                .event(
                    "Post browser failure: carousel_revalidation_readiness.",
                    true,
                )
                .await;
            return Err(error);
        }
    };
    let mut facts = super::scripts::signature_diagnostics(&expected.signature, &actual.signature);
    facts.extend([
        ("phase".into(), json!("carousel_revalidation")),
        ("kind".into(), json!(actual.kind)),
        ("next".into(), json!(actual.next)),
        (
            "signature_equal".into(),
            json!(super::scripts::equivalent(
                &actual.signature,
                &expected.signature
            )),
        ),
        (
            "raw_signature_equal".into(),
            json!(actual.signature == expected.signature),
        ),
    ]);
    browser.pipe.trace(
        "carousel",
        "observe",
        "info",
        json!({"shortcode":shortcode}),
        Value::Object(facts),
        None,
    );
    let next_matches = if require_next {
        actual.next
    } else {
        actual.next == expected.next
    };
    let same_identity = super::scripts::equivalent(&actual.signature, &expected.signature);
    if actual.kind != expected.kind || !next_matches || !same_identity {
        let reason = if actual.kind != expected.kind {
            "kind_changed"
        } else if !same_identity && require_next {
            "identity_changed"
        } else if !next_matches && require_next {
            "missing"
        } else if !next_matches {
            "next_control_changed"
        } else {
            "identity_changed"
        };
        browser.pipe.trace(
            "carousel",
            "fail",
            "warning",
            json!({"shortcode":shortcode}),
            json!({"phase":"carousel_revalidation","reason":reason}),
            None,
        );
        let _ = browser
            .pipe
            .event(
                &format!("Post browser failure: carousel_revalidation; reason={reason}."),
                true,
            )
            .await;
        return Err(Error::new(Kind::Media).at_local_operation(LocalOperation::MediaObservation));
    }
    Ok(actual)
}
fn resumed_outcome(resume: &PostResumeResponse, without_navigation: bool) -> PostOutcome {
    PostOutcome {
        reused: resume.slides.len() as u64,
        outside: resume.date_action.as_str() == "outside_window",
        limited: resume.date_action.as_str() == "deferred_limit",
        deferred: resume.date_action.as_str() == "deferred_error"
            && resume.acquisition_skipped != Some(true),
        acquisition_skipped: resume.acquisition_skipped == Some(true),
        without_navigation,
        ..Default::default()
    }
}
pub fn recoverable(error: &Error) -> Option<(&'static str, &'static str)> {
    match error.kind {
        Kind::Navigation | Kind::EmptyDocument => Some(("navigation", "navigation_failed")),
        Kind::Publication => Some(("publication", "publication_unavailable")),
        Kind::Media | Kind::PipeTimeout => Some(("carousel", "carousel_incomplete")),
        Kind::Validation if error.is_deferrable_carousel_history_conflict() => {
            Some(("carousel", "carousel_incomplete"))
        }
        Kind::Download => Some(("download", "download_failed")),
        Kind::Analysis => Some(("analysis", "analysis_failed")),
        _ => None,
    }
}
/// Only established post-local outcomes can become a remembered skip. Command
/// acknowledgement and network failures remain retryable across Resume.
pub fn permanent_skip(error: &Error) -> Option<(&'static str, &'static str)> {
    match error.kind {
        Kind::Navigation if error.is_confirmed_missing_profile_link() => recoverable(error),
        Kind::Publication | Kind::Media | Kind::Download => recoverable(error),
        Kind::Analysis if error.is_analysis_input_failure() => recoverable(error),
        Kind::Validation if error.is_deferrable_carousel_history_conflict() => recoverable(error),
        _ => None,
    }
}
pub fn skip_message(reason: &str) -> &'static str {
    match reason {
        "publication_unavailable" => "publication details could not be read",
        "media_unavailable" => "photo or video content was unavailable",
        "carousel_incomplete" => "the carousel could not be read reliably",
        "download_failed" => "the original photo was unavailable",
        "analysis_failed" => "the photo could not be analysed",
        "membership_unverified" => "the registered post could not be verified in this profile",
        "membership_unavailable" => "the registered post is unavailable",
        "navigation_failed" => "the post could not be opened",
        _ => "the post could not be acquired",
    }
}
#[cfg(all(test, unix))]
#[path = "workflow_seal_tests.rs"]
mod seal_tests;
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{
        api::Mutation,
        test_http::{Peer, Reply, claim},
    };
    use muselens_core::contracts::Validate;

    #[test]
    fn permanent_post_skips_exclude_temporary_session_and_ambiguous_failures() {
        for kind in [Kind::Media, Kind::Publication, Kind::Download] {
            assert!(permanent_skip(&Error::new(kind)).is_some());
        }
        for kind in [
            Kind::PipeTimeout,
            Kind::Navigation,
            Kind::EmptyDocument,
            Kind::Transport,
            Kind::Service,
            Kind::Login,
            Kind::Restriction,
            Kind::RateLimited,
            Kind::LeaseLost,
            Kind::Stopped,
            Kind::Validation,
            Kind::Analysis,
        ] {
            assert!(permanent_skip(&Error::new(kind)).is_none());
        }
        assert!(
            permanent_skip(&Error::new(Kind::Analysis).with_analysis_input_failure()).is_some()
        );
        assert!(
            permanent_skip(&Error::http(409, "conflict".into()).at_operation("asset.preflight"))
                .is_none()
        );
    }

    #[test]
    fn finite_scope_cutoff_is_inclusive_and_requires_original_scope() {
        let mut value = json!(claim(uuid::Uuid::new_v4()));
        value["scope"] = json!({"version":1,"published_at_or_before":"2026-11-08T00:00:00Z"});
        let mut job = ClaimResponse::decode(value).unwrap();
        assert!(!publication_after_cutoff(&job, "2026-11-07T23:59:59Z").unwrap());
        assert!(!publication_after_cutoff(&job, "2026-11-08T09:00:00+09:00").unwrap());
        assert!(publication_after_cutoff(&job, "2026-11-08T00:00:00.000001Z").unwrap());
        assert_eq!(
            publication_after_cutoff(&job, "unknown").unwrap_err().kind,
            Kind::Publication
        );
        job.scope = None;
        assert_eq!(
            publication_after_cutoff(&job, "2026-11-07T00:00:00Z")
                .unwrap_err()
                .kind,
            Kind::Protocol
        );
    }

    #[test]
    fn worklist_entry_capability_requires_exact_nonterminal_resume_and_profile() {
        let mut job = claim(uuid::Uuid::new_v4());
        let settings = Settings::fixture();
        let mut resume = PostResumeResponse::decode(json!({
            "shortcode":"RegisteredPost", "post_id":1, "carousel_complete":false,
            "date_action":"process", "expected_assets":null, "terminal_for_job":false,
            "slides":[]
        }))
        .unwrap();
        assert!(WorklistPost::after_resume(&job, &settings, "RegisteredPost", &resume).is_ok());
        assert!(WorklistPost::after_resume(&job, &settings, "DifferentPost", &resume).is_err());
        job.profile.username = "different_profile".into();
        assert!(WorklistPost::after_resume(&job, &settings, "RegisteredPost", &resume).is_err());
        job.profile.username = settings.profile.clone();
        resume.terminal_for_job = true;
        assert!(WorklistPost::after_resume(&job, &settings, "RegisteredPost", &resume).is_err());
    }

    #[test]
    fn carousel_history_refusals_preserve_canonical_source_bounds_and_valid_finality() {
        let mut resume = PostResumeResponse::decode(json!({
            "shortcode":"PrivatePost", "post_id":1, "carousel_complete":false,
            "date_action":"process", "expected_assets":null, "terminal_for_job":false,
            "slides":[
                {"slide_index":1,"stable_key":"instagram:PrivatePost:0001","kind":"photo","state":"retained"},
                {"slide_index":2,"stable_key":"instagram:PrivatePost:0002","kind":"photo","state":"redeclare"}
            ]
        })).unwrap();
        let first = "instagram:PrivatePost:0001";
        let item = |kind: &str, next| Media {
            kind: kind.to_owned(),
            signature: "PRIVATE_MEDIA_IDENTITY".into(),
            next,
            url: Some("https://private.invalid/PRIVATE_ORIGINAL".into()),
        };
        let other = "instagram:PrivatePost:9999";
        for (kind, next, limit, expected, stored_key, reason) in [
            ("photo", true, 1, None, first, "safety_limit"),
            ("photo", false, 100, Some(2), first, "early_final"),
            ("photo", false, 100, None, first, "early_final"),
            ("video", false, 100, Some(2), first, "kind_identity"),
            ("photo", false, 100, Some(2), other, "ordinal_key"),
            ("video", false, 100, Some(2), other, "ordinal_key"),
            ("video", true, 100, None, first, "kind_identity"),
            ("video", true, 100, Some(2), first, "kind_identity"),
            ("photo", true, 100, None, other, "ordinal_key"),
            ("video", true, 100, Some(2), other, "ordinal_key"),
        ] {
            resume.carousel_complete = expected.is_some();
            resume.expected_assets = expected;
            resume.slides[0].stable_key = stored_key.into();
            let error =
                validate_carousel_history(&resume, &item(kind, next), 1, limit, first).unwrap_err();
            assert_eq!(error.kind, Kind::Validation);
            assert!(!error.retryable() && !error.definite());
            assert_eq!(
                recoverable(&error),
                (reason == "kind_identity").then_some(("carousel", "carousel_incomplete"))
            );
            let diagnostic = error.diagnostic();
            assert!(diagnostic.contains(&format!(
                "reason={reason}; slide=1; source_count=2; source_max=2;"
            )));
            assert!(diagnostic.ends_with("Checkpoint retained."));
            // Later redeclare rows still block premature finality, without a
            // diagnostic falsely claiming that their bytes were accepted.
            assert!(!diagnostic.contains("accepted"));
            for output in [diagnostic, error.to_string(), format!("{error:?}")] {
                assert!(!output.contains("PrivatePost"));
                assert!(!output.contains("PRIVATE"));
                assert!(!output.contains("https://"));
                assert!(output.len() < 512);
            }
        }
        resume.carousel_complete = false;
        resume.expected_assets = None;
        resume.slides[0].stable_key = first.into();
        validate_carousel_history(&resume, &item("photo", true), 1, 100, first).unwrap();
        validate_carousel_history(
            &resume,
            &item("photo", false),
            2,
            100,
            "instagram:PrivatePost:0002",
        )
        .unwrap();
        resume.carousel_complete = true;
        resume.expected_assets = Some(2);
        validate_carousel_history(&resume, &item("photo", true), 1, 100, first).unwrap();
        validate_carousel_history(
            &resume,
            &item("photo", false),
            2,
            100,
            "instagram:PrivatePost:0002",
        )
        .unwrap();
        let mut duplicate = resume.slides[0].clone();
        duplicate.stable_key = other.into();
        resume.slides.push(duplicate);
        let ambiguous =
            validate_carousel_history(&resume, &item("video", true), 1, 100, first).unwrap_err();
        assert_eq!(recoverable(&ambiguous), None);
        assert!(ambiguous.diagnostic().contains("reason=ordinal_key"));
        let Err(missing_next) = canonical_carousel_slide(&resume, 1, first) else {
            panic!("Duplicate history must fail the canonical key check");
        };
        assert_eq!(recoverable(&missing_next), None);
        assert!(missing_next.diagnostic().contains("reason=ordinal_key"));
    }

    #[test]
    fn observed_completed_count_mismatch_defers_without_retrying_or_softening_api_conflicts() {
        let resume = PostResumeResponse::decode(json!({
            "shortcode":"PrivatePost", "post_id":1, "carousel_complete":true,
            "date_action":"process", "expected_assets":1, "terminal_for_job":false,
            "slides":[
                {"slide_index":1,"stable_key":"instagram:PrivatePost:0001","kind":"photo","state":"filtered"}
            ]
        })).unwrap();
        let mut item = Media {
            kind: "photo".to_owned(),
            signature: "PRIVATE_MEDIA_IDENTITY".to_owned(),
            next: true,
            url: None,
        };
        let key = "instagram:PrivatePost:0001";
        let error = validate_carousel_history(&resume, &item, 1, 100, key).unwrap_err();
        assert_eq!(error.kind, Kind::Validation);
        assert!(!error.retryable() && !error.definite());
        assert_eq!(
            recoverable(&error),
            Some(("carousel", "carousel_incomplete"))
        );
        assert!(error.diagnostic().contains("reason=completed_count"));
        assert!(recoverable(&Error::new(Kind::Validation)).is_none());
        assert!(
            recoverable(&Error::http(409, "conflict".into()).at_operation("asset.preflight"))
                .is_none()
        );
        item.next = false;
        validate_carousel_history(&resume, &item, 1, 100, key).unwrap();
    }

    #[tokio::test]
    async fn revalidation_reports_only_the_changed_fact_and_preserves_the_media_failure() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        for change in 0..2 {
            let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
            native.set_nonblocking(true).unwrap();
            let pipe =
                NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
                    .unwrap();
            let messages = Arc::new(Mutex::new(Vec::new()));
            let captured = messages.clone();
            let task = tokio::spawn(async move {
                let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).await.unwrap() == 0 {
                        break;
                    }
                    let request: Value = serde_json::from_str(&line).unwrap();
                    if request["type"] == "event" {
                        captured
                            .lock()
                            .unwrap()
                            .push(request["message"].as_str().unwrap().to_owned());
                        continue;
                    }
                    let value = match request["op"].as_str().unwrap() {
                        "begin" => "ready".to_owned(),
                        "close" => "closed".to_owned(),
                        "evaluate" if request["args"]["script"] == super::super::scripts::STATUS => json!({
                            "ready":"complete","origin":"https://www.instagram.com","path":"/p/PrivateCode/",
                            "state":"ok","reason":"","hasMain":true,"hasArticle":true,"visibility":"visible",
                            "bodyPresent":true,"bodyChildCount":3,"bodyNodeCount":3,"scriptCount":2,
                            "styleSheetCount":1,"resourceCount":4,"htmlLength":1000000
                        }).to_string(),
                        "evaluate" => json!({"kind":"photo","signature":json!({"v":2,"kind":"photo","strong":["/PRIVATE_ORIGINAL"],"fallback":[]}).to_string(),
                            "owners":["fixture_profile"],"next":false,"nextCount":0,"url":"https://cdn.example.test/PRIVATE_ORIGINAL"}).to_string(),
                        _ => panic!("Revalidation cannot navigate or click"),
                    };
                    let mut response = serde_json::to_vec(&json!({"v":1,"type":"response","id":request["id"],"generation":request["generation"],"ok":true,"result":value})).unwrap();
                    response.push(b'\n');
                    if reader.get_mut().write_all(&response).await.is_err() {
                        break;
                    }
                }
            });
            let mut settings = Settings::fixture();
            settings.poll = 0.001;
            let mut browser = Browser::begin(pipe, settings, crate::lease::Cancellation::default())
                .await
                .unwrap();
            let expected = Media {
                kind: "photo".into(),
                signature: json!({"v":2,"kind":"photo","strong":[if change == 0 { "/PRIVATE_ORIGINAL" } else { "/DIFFERENT_ORIGINAL" }],"fallback":[]}).to_string(),
                next: change == 0,
                url: None,
            };
            let error = revalidate(&mut browser, "PrivateCode", &expected)
                .await
                .err()
                .unwrap();
            assert_eq!(error.kind, Kind::Media);
            assert!(
                error
                    .diagnostic()
                    .starts_with("Local operation media_observation failed.")
            );
            assert_eq!(
                recoverable(&error),
                Some(("carousel", "carousel_incomplete"))
            );
            assert!(!error.retryable() && !error.definite());
            for output in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
                assert!(!output.contains("PrivateCode"));
                assert!(!output.contains("ORIGINAL"));
                assert!(!output.contains("https://"));
            }
            browser.close().await.unwrap();
            let events = messages.lock().unwrap();
            assert!(events.contains(&format!(
                "Post browser failure: carousel_revalidation; reason={}.",
                if change == 0 {
                    "next_control_changed"
                } else {
                    "identity_changed"
                }
            )));
            assert!(
                events.iter().all(
                    |message| !message.contains("PrivateCode") && !message.contains("ORIGINAL")
                )
            );
            drop(events);
            task.abort();
        }
    }

    #[tokio::test]
    async fn valid_response_for_another_post_retains_exact_receipt() {
        let directory = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
        std::fs::set_permissions(
            directory.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let journal = Journal::open(directory.path().join("journal.json")).unwrap();
        let campaign = uuid::Uuid::new_v4();
        journal.begin(campaign, None, &"a".repeat(64)).unwrap();
        let job = claim(campaign);
        journal
            .checkpoint(campaign, job.job_id, job.run_id, job.lease_expires_at.utc())
            .unwrap();
        let wrong = json!({
            "shortcode":"AnotherPost", "post_id":1, "carousel_complete":false,
            "date_action":"process", "expected_assets":null, "slides":[], "terminal_for_job":false
        });
        PostResumeResponse::decode(wrong.clone()).unwrap();
        let peer = Peer::start(vec![Reply::Json(200, wrong)], uuid::Uuid::new_v4()).await;
        let body = lease_body(&job);
        let receipt = envelope(job.job_id, Some("ExpectedPost"), None, &body).unwrap();
        let mutation = Mutation {
            journal: &journal,
            run: job.run_id,
            operation: "post.resume",
            receipt: &receipt,
            attempts: 1,
            backoff: 0.0,
            max_backoff: 0.0,
            guard: None,
            response_binding: None,
        };
        let failed: Result<PostResumeResponse> = peer
            .client
            .mutation(
                &mutation,
                &format!("/api/v1/jobs/{}/posts/ExpectedPost/resume", job.job_id),
                &body,
                false,
                |value| bound_post(value, "ExpectedPost"),
            )
            .await;
        assert_eq!(failed.err().unwrap().kind, Kind::Protocol);
        let records = journal.state().unwrap().records;
        assert_eq!(records.len(), 1);
        assert_eq!(
            records[0].request_sha256,
            crate::journal::digest("post.resume", &receipt).unwrap()
        );
        let requests = peer.finish().await;
        assert_eq!(
            requests[0].idempotency,
            Some(records[0].request_id.to_string())
        );
    }
}
