//! What happens to a photo that was downloaded: the server is told of it, a person is looked for
//! here if the server wants to know, and the server says whether it needs the bytes.
use super::*;
use crate::app::progress::{Phase, Update};

pub struct PhotoProcessing<'a> {
    pub api: &'a ApiClient,
    pub job: &'a ClaimResponse,
    pub journal: &'a Journal,
    pub lease: &'a Lease,
    pub pipe: &'a NativePipe,
    pub settings: &'a Settings,
    pub descriptor: &'a AssetDescriptor,
    pub fetched: &'a Fetched,
}
/// How long the steps of one photo took, for the logs. A step that was not needed has no time.
#[derive(Default)]
pub(super) struct Took {
    pub(super) registration: Duration,
    pub(super) person: Option<Duration>,
    pub(super) archive: Option<Duration>,
}
impl Took {
    /// The archive is looked at only after the person check, and only for a photo that is kept.
    pub(super) fn line(&self, slide: u32) -> String {
        let mut line = format!(
            "Slide {slide}: time registration_ms={}",
            self.registration.as_millis()
        );
        for (name, step) in [("person_ms", self.person), ("archive_ms", self.archive)] {
            if let Some(step) = step {
                line.push_str(&format!(" {name}={}", step.as_millis()));
            }
        }
        line.push('.');
        line
    }
}
/// The look into the archive is mostly done soon, so the server is asked early at first.
pub(super) fn asks_again_in(asked: u32, poll: f64) -> f64 {
    (0.125 * f64::from(1u32 << asked.min(3))).min(poll)
}
pub(super) fn check_receipt_wait_deadline(now: Instant, deadline: Instant) -> Result<()> {
    if now >= deadline {
        return Err(
            Error::new(Kind::StorageAway).at_local_operation(LocalOperation::ReceiptVerification)
        );
    }
    Ok(())
}
impl PhotoProcessing<'_> {
    pub async fn process(&self) -> Result<AssetReceiptSnapshot> {
        let message = self.introduction().await?;
        let mut took = Took::default();
        let registering = Instant::now();
        let mut current = self.preflight(&message).await?;
        took.registration = registering.elapsed();
        let mut verifying = Instant::now();
        let policy = self.policy()?;
        let receipt_wait =
            Duration::from_secs_f64((self.settings.download * 2.0).clamp(60.0, 600.0));
        let mut deadline = Instant::now() + receipt_wait;
        let mut asked = 0;
        loop {
            self.lease.check().await?;
            // The server is through with this photo. The post waits, and the others go on.
            match current.state {
                ReceiptState::DeferredError => return Err(Error::photo_given_up()),
                ReceiptState::Quarantined => return Err(Error::photo_set_aside()),
                _ => {}
            }
            match current.action {
                ReceiptAction::Upload | ReceiptAction::Complete => {
                    if current.state != ReceiptState::Filtered {
                        took.archive = Some(verifying.elapsed());
                    }
                    self.pipe
                        .event(&took.line(self.descriptor.slide_index), false)
                        .await?;
                    if current.action == ReceiptAction::Complete {
                        self.tell_complete(&current).await?;
                    }
                    return Ok(current);
                }
                ReceiptAction::Analyze => {
                    let (report, time) = self.look_for_a_person(&current, &policy).await?;
                    took.person = Some(time);
                    verifying = Instant::now();
                    asked = 0;
                    current = self.hand_in(&current, &report).await?;
                    // The time of the person check is not the time of the server.
                    deadline = Instant::now() + receipt_wait;
                }
                ReceiptAction::Wait => {
                    self.wait_for_the_server(asked, deadline).await?;
                    asked += 1;
                    current = self.ask(&current).await?;
                }
            }
        }
    }

    /// The first message about the photo, checked once more before it goes out.
    async fn introduction(&self) -> Result<Value> {
        self.lease.check().await?;
        self.fetched.verify()?;
        self.pipe
            .event(
                &format!(
                    "Slide {}: SHA-256, SHA-512 and BLAKE3 calculated for {} bytes.",
                    self.descriptor.slide_index, self.fetched.identity.byte_size
                ),
                false,
            )
            .await?;
        let mut body = lease_body(self.job);
        body["contract_version"] = json!(1);
        body["descriptor"] =
            serde_json::to_value(self.descriptor).map_err(crate::base::error::protocol)?;
        body["byte_identity"] =
            serde_json::to_value(&self.fetched.identity).map_err(crate::base::error::protocol)?;
        self.pipe
            .event("Sending content preflight to the server.", false)
            .await?;
        Ok(body)
    }

    async fn preflight(&self, body: &Value) -> Result<AssetReceiptSnapshot> {
        let request = envelope(self.job.job_id, None, None, body)?;
        self.api
            .mutation(
                &mutation(
                    self.journal,
                    self.job,
                    self.settings,
                    "asset.preflight",
                    &request,
                )
                .guarded(self.lease),
                &format!("/api/v1/jobs/{}/assets/preflight", self.job.job_id),
                body,
                false,
                |v| receipt(v, self.job, &self.fetched.identity, None),
            )
            .await
    }

    fn policy(&self) -> Result<AnalysisPolicy> {
        let policy: AnalysisPolicy = serde_json::from_value(
            self.job.configuration.document["processing"].clone(),
        )
        .map_err(|error| {
            crate::base::error::protocol(error).at_local_operation(LocalOperation::ImageAnalysis)
        })?;
        policy.validate_supported().map_err(|error| {
            Error::from(error).at_local_operation(LocalOperation::ImageAnalysis)
        })?;
        Ok(policy)
    }

    async fn tell_complete(&self, current: &AssetReceiptSnapshot) -> Result<()> {
        self.pipe.trace("verification","end","info",json!({}),json!({"outcome":if current.state==ReceiptState::Filtered{"filtered"}else if current.state==ReceiptState::Retained && current.verified_file_version_id.is_some() && current.verification_origin.as_deref()==Some("archive_file"){"saved"}else{"unknown"}}),None);
        if current.state == ReceiptState::Retained
            && current.verified_file_version_id.is_some()
            && current.verification_origin.as_deref() == Some("archive_file")
        {
            self.pipe
                .news(
                    News::PhotoKept,
                    Some(self.descriptor.slide_index as u64),
                    &format!(
                        "Slide {}: Saved. Server verified the retained archive file.",
                        self.descriptor.slide_index
                    ),
                    false,
                )
                .await?;
        } else if current.state == ReceiptState::Filtered {
            self.pipe
                .news(
                    News::PhotoNoPerson,
                    Some(self.descriptor.slide_index as u64),
                    &format!(
                        "Slide {}: server confirmed filtering by the pinned policy.",
                        self.descriptor.slide_index
                    ),
                    false,
                )
                .await?;
        }
        let step = if current.state == ReceiptState::Filtered {
            Step::NoPerson
        } else {
            Step::Kept
        };
        self.pipe
            .show_photo(&Photo::of(self.descriptor, step))
            .await;
        Ok(())
    }

    /// Looks for a person on this computer. An uncertain photo is refused where the policy
    /// says so.
    async fn look_for_a_person(
        &self,
        current: &AssetReceiptSnapshot,
        policy: &AnalysisPolicy,
    ) -> Result<(ProcessingReport, Duration)> {
        let analysis_started = Instant::now();
        self.pipe.trace("analysis","begin","info",json!({}),json!({"operation":"analyze","disabled":false,"byte_size":self.fetched.identity.byte_size}),None);
        self.pipe.progress(Update::Phase(Phase::Analysis)).await?;
        self.pipe
            .event(
                &format!(
                    "Slide {}: analyzing person presence locally with YOLO11n.",
                    self.descriptor.slide_index,
                ),
                false,
            )
            .await?;
        self.pipe
            .show_photo(&Photo::of(self.descriptor, Step::Person))
            .await;
        let value = PersonCheck {
            pipe: self.pipe,
            lease: self.lease,
            fetched: self.fetched,
            policy,
            backoff: self.settings.backoff,
            max_backoff: self.settings.max_backoff,
        }
        .run()
        .await?;
        let took = analysis_started.elapsed();
        let report_id = Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!(
                "instagram-report:{}:{}:{}",
                current.receipt_id, self.fetched.identity.sha256, policy.policy_sha256
            )
            .as_bytes(),
        );
        let report:ProcessingReport=serde_json::from_value(json!({"report_id":report_id,"byte_identity":self.fetched.identity,"metadata":value["metadata"],"analysis":value["analysis"]})).map_err(|error| crate::base::error::protocol(error).at_local_operation(LocalOperation::ImageAnalysis))?;
        muselens_core::photos::media::verify_report(&report, policy, &self.fetched.identity)
            .map_err(|error| {
                Error::from(error).at_local_operation(LocalOperation::ImageAnalysis)
            })?;
        if !compatible_mime(&report.metadata.mime_type, &self.fetched.mime) {
            return Err(
                Error::new(Kind::Validation).at_local_operation(LocalOperation::ImageAnalysis)
            );
        }
        self.tell_person(current, policy, &report, analysis_started)
            .await?;
        // The same rule as on the server. Policy 2 refuses uncertain photos.
        let Ok((retained, _)) =
            muselens_core::photos::media::retention_decision(&report.analysis, policy)
        else {
            return Err(Error::new(Kind::Analysis)
                .with_analysis_input_failure()
                .at_local_operation(LocalOperation::ImageAnalysis));
        };
        if retained {
            // With the report the server looks for the same photo on the NAS. For one
            // that is not saved it does not look.
            self.pipe
                .show_photo(&Photo::of(self.descriptor, Step::Comparing))
                .await;
        }
        Ok((report, took))
    }

    async fn tell_person(
        &self,
        current: &AssetReceiptSnapshot,
        policy: &AnalysisPolicy,
        report: &ProcessingReport,
        analysis_started: Instant,
    ) -> Result<()> {
        let components = report.analysis.evidence["components"].as_array();
        let sure = components
            .and_then(|components| components.first())
            .and_then(|component| component["score"].as_f64());
        let seen = components
            .and_then(|components| components.first())
            .map_or(&serde_json::Value::Null, |component| {
                &component["detections"][0]["bbox_xywh"]
            });
        self.pipe
            .show_photo(
                &Photo::of(self.descriptor, Step::Person)
                    .with_person(sure)
                    .with_outline(
                        seen,
                        report.metadata.width.into(),
                        report.metadata.height.into(),
                    ),
            )
            .await;
        let weak = components.map_or(0, |components| {
            components
                .iter()
                .filter(|component| {
                    component["decision"] == "uncertain" && component["state"] == "ok"
                })
                .count()
        });
        let errors = components.map_or(0, |components| {
            components
                .iter()
                .filter(|component| component["state"] == "error")
                .count()
        });
        self.pipe.trace("analysis","end",if report.analysis.had_error{"warning"}else{"info"},json!({}),json!({"operation":"analyze","decision":match report.analysis.decision {muselens_core::photos::media::AnalysisDecision::Human=>"human",muselens_core::photos::media::AnalysisDecision::Uncertain=>"uncertain",muselens_core::photos::media::AnalysisDecision::NoHuman=>"non_human"},"disabled":false,"had_error":report.analysis.had_error,"weak_count":weak,"error_count":errors,"integrity_verified":true}),Some(analysis_started.elapsed()));
        self.pipe
            .progress(Update::Analysis {
                asset_id: current.asset_id,
                decision: report.analysis.decision,
                disabled: false,
                had_error: report.analysis.had_error,
            })
            .await?;
        self.pipe
            .event(
                &format!(
                    "Slide {}: analysis result={}{}.",
                    self.descriptor.slide_index,
                    report.analysis.decision.as_str(),
                    if report.analysis.had_error {
                        "; inference reported an error"
                    } else {
                        ""
                    }
                ),
                report.analysis.had_error,
            )
            .await?;
        self.pipe
            .processing(
                &report.analysis.runtime_provider,
                Some(policy.person_settings()?),
            )
            .await?;
        Ok(())
    }

    async fn hand_in(
        &self,
        current: &AssetReceiptSnapshot,
        report: &ProcessingReport,
    ) -> Result<AssetReceiptSnapshot> {
        let mut body = lease_body(self.job);
        body["contract_version"] = json!(1);
        body["receipt_id"] = json!(current.receipt_id);
        body["report"] = serde_json::to_value(report).map_err(|error| {
            crate::base::error::protocol(error).at_local_operation(LocalOperation::ImageAnalysis)
        })?;
        let request = envelope(self.job.job_id, None, Some(current.asset_id as i64), &body)?;
        let next = self
            .api
            .mutation(
                &mutation(
                    self.journal,
                    self.job,
                    self.settings,
                    "asset.analysis",
                    &request,
                )
                .guarded(self.lease),
                &format!(
                    "/api/v1/jobs/{}/assets/{}/analysis",
                    self.job.job_id, current.asset_id
                ),
                &body,
                false,
                |v| {
                    let r = receipt(v, self.job, &self.fetched.identity, Some(current))?;
                    if r.report_id.as_deref() != Some(&report.report_id) {
                        return Err(Error::new(Kind::Protocol));
                    }
                    Ok(r)
                },
            )
            .await?;
        if next.action == ReceiptAction::Analyze {
            return Err(Error::new(Kind::Protocol)
                .at_operation("asset.analysis")
                .at_stage(ApiStage::Acknowledgement));
        }
        Ok(next)
    }

    async fn wait_for_the_server(&self, asked: u32, deadline: Instant) -> Result<()> {
        self.pipe.trace(
            "verification",
            "observe",
            "info",
            json!({}),
            json!({"outcome":"pending","pending":1}),
            None,
        );
        self.pipe
            .progress(Update::Phase(Phase::Verification))
            .await?;
        check_receipt_wait_deadline(Instant::now(), deadline)?;
        self.lease
            .wait(asks_again_in(asked, self.settings.poll))
            .await?;
        Ok(())
    }

    async fn ask(&self, current: &AssetReceiptSnapshot) -> Result<AssetReceiptSnapshot> {
        let value = self
            .api
            .request(
                reqwest::Method::GET,
                &format!(
                    "/api/v1/jobs/{}/asset-receipts/{}",
                    self.job.job_id, current.receipt_id
                ),
                None,
                None,
                false,
            )
            .await?;
        receipt(value, self.job, &self.fetched.identity, Some(current))
    }
}
