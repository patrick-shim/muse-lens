//! Registering the photos of a post with the server, and closing it.
use super::*;

pub(super) fn bound_post<T: muselens_core::contracts::Validate>(
    value: Option<Value>,
    shortcode: &str,
) -> Result<T> {
    let value = crate::server::api::required(value)?;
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
    let result: UploadInitResponse = crate::server::api::typed(value)?;
    if result.descriptor_sha256 != muselens_core::base::canonical::sha256(descriptor)?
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

impl Work<'_> {
    pub(super) async fn seal(
        &self,
        shortcode: &str,
        post_id: i64,
        slides: &[ObservedSlide],
        absent: &[i64],
    ) -> Result<()> {
        self.pipe.trace("carousel","begin","info",json!({"shortcode":shortcode}),json!({"phase":"finality","operation":"post.seal","observed_slides":slides.len(),"final_slide":true}),None);
        let result = async {
            self.lease.check().await?;
            if slides.is_empty() || slides.len() > self.settings.max_slides {
                return Err(Error::new(Kind::Validation));
            }
            let mut body = lease_body(self.job);
            body["slides"] = serde_json::to_value(slides).map_err(crate::base::error::protocol)?;
            if !absent.is_empty() {
                body["absent"] = json!(absent);
            }
            let records = PostSealRequest::decode(body.clone())?.records();
            let receipt = envelope(self.job.job_id, Some(shortcode), None, &body)?;
            self.api
                .mutation(
                    &mutation(self.journal, self.job, self.settings, "post.seal", &receipt)
                        .guarded(self.lease)
                        .expect_post_seal(PostSealExpectation {
                            post_id,
                            shortcode: shortcode.to_owned(),
                            expected_assets: records as i64,
                        }),
                    &format!("/api/v1/jobs/{}/posts/{shortcode}/seal", self.job.job_id),
                    &body,
                    false,
                    crate::server::api::typed::<PostSealResponse>,
                )
                .await?;
            Ok(())
        };
        let result = result.await;
        self.pipe.trace("carousel",if result.is_ok(){"end"}else{"fail"},if result.is_ok(){"info"}else{"warning"},json!({"shortcode":shortcode}),json!({"phase":"finality","operation":"post.seal","outcome":if result.is_ok(){"accepted"}else{"failed"},"observed_slides":slides.len()}),None);
        result.map_err(|error: Error| error.at_local_operation(LocalOperation::CarouselSeal))
    }
    pub(super) async fn initialize(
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
        let mut body = serde_json::to_value(descriptor).map_err(crate::base::error::protocol)?;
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
