//! What an answer of the server has to match before a saved step counts as done.
use super::*;

/// Nonsecret response identity, attached atomically to its mutation receipt.
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(tag = "operation", content = "expected", deny_unknown_fields)]
pub enum ReceiptBinding {
    #[serde(rename = "post.seal")]
    PostSeal(PostSealExpectation),
    #[serde(rename = "post.defer")]
    OwnershipSkip(OwnershipSkipExpectation),
    #[serde(rename = "post.skip")]
    AcquisitionSkip(AcquisitionSkipExpectation),
    #[serde(rename = "job.processing_upgrade")]
    ProcessingUpgrade(ProcessingUpgradeExpectation),
}
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OwnershipSkipExpectation {
    pub shortcode: String,
}
impl OwnershipSkipExpectation {
    pub(super) fn validate(&self) -> Result<()> {
        if !(1..=64).contains(&self.shortcode.len())
            || !self
                .shortcode
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }

    pub(super) fn request(&self, receipt: &Value, job: Uuid) -> Result<PostDeferRequest> {
        self.validate()?;
        if receipt["job_id"] != job.to_string() || receipt["shortcode"] != self.shortcode {
            return Err(Error::new(Kind::Protocol));
        }
        let mut body = receipt
            .as_object()
            .cloned()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        body.remove("job_id");
        body.remove("shortcode");
        let request = PostDeferRequest::decode(Value::Object(body))?;
        if request.stage != PostDeferRequestStage::Ownership
            || request.reason != PostDeferRequestReason::OwnershipUnverified
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(request)
    }
}
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AcquisitionSkipExpectation {
    pub shortcode: String,
}
impl AcquisitionSkipExpectation {
    pub(super) fn validate(&self) -> Result<()> {
        OwnershipSkipExpectation {
            shortcode: self.shortcode.clone(),
        }
        .validate()
    }
    pub(super) fn request(&self, receipt: &Value, job: Uuid) -> Result<PostSkipRequest> {
        self.validate()?;
        if receipt["job_id"] != job.to_string() || receipt["shortcode"] != self.shortcode {
            return Err(Error::new(Kind::Protocol));
        }
        let mut body = receipt
            .as_object()
            .cloned()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        body.remove("job_id");
        body.remove("shortcode");
        Ok(PostSkipRequest::decode(Value::Object(body))?)
    }
}
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProcessingUpgradeExpectation {
    pub job_id: Uuid,
    pub request: ProcessingUpgradeRequest,
}
impl ProcessingUpgradeExpectation {
    pub(super) fn validate(&self) -> Result<()> {
        self.request.validate()?;
        if self.job_id.is_nil()
            || self.request.previous_model_manifest_sha256 == self.request.model_manifest_sha256
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
    pub fn body(&self) -> Result<Value> {
        self.validate()?;
        serde_json::to_value(&self.request).map_err(crate::base::error::protocol)
    }
    pub fn receipt(&self) -> Result<Value> {
        envelope(self.job_id, None, None, &self.body()?)
    }
    pub fn response(&self, value: Value) -> Result<ProcessingUpgradeResponse> {
        self.validate()?;
        let response = ProcessingUpgradeResponse::decode(value)?;
        response.policy.validate_supported()?;
        if response.campaign_id != self.request.campaign_id
            || response.job_id != self.job_id
            || response.previous_run_id != self.request.previous_run_id
            || response.previous_model_manifest_sha256
                != self.request.previous_model_manifest_sha256
            || response.model_manifest_sha256 != self.request.model_manifest_sha256
            || response.policy.model_manifest_sha256 != response.model_manifest_sha256
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(response)
    }
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PostSealExpectation {
    pub post_id: i64,
    pub shortcode: String,
    pub expected_assets: i64,
}
impl PostSealExpectation {
    pub(super) fn validate(&self) -> Result<()> {
        PostSealResponse::decode(
            serde_json::to_value(self).map_err(crate::base::error::protocol)?,
        )?;
        Ok(())
    }
    pub fn validate_response(&self, value: &Value) -> Result<()> {
        self.validate()?;
        let response = PostSealResponse::decode(value.clone())?;
        if response.post_id != self.post_id
            || response.shortcode != self.shortcode
            || response.expected_assets != self.expected_assets
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
}
impl ReceiptBinding {
    pub fn validate_dispatch(&self, path: &str, body: &Value, receipt: &Value) -> Result<()> {
        let expected = match self {
            Self::PostSeal(expected) => expected,
            Self::OwnershipSkip(expected) => {
                let job = receipt["job_id"]
                    .as_str()
                    .and_then(|value| Uuid::parse_str(value).ok())
                    .ok_or_else(|| Error::new(Kind::Protocol))?;
                expected.request(receipt, job)?;
                PostDeferRequest::decode(body.clone())?;
                if path != format!("/api/v1/jobs/{job}/posts/{}/defer", expected.shortcode)
                    || envelope(job, Some(&expected.shortcode), None, body)? != *receipt
                {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
            Self::AcquisitionSkip(expected) => {
                let job = receipt["job_id"]
                    .as_str()
                    .and_then(|value| Uuid::parse_str(value).ok())
                    .ok_or_else(|| Error::new(Kind::Protocol))?;
                expected.request(receipt, job)?;
                PostSkipRequest::decode(body.clone())?;
                if path != format!("/api/v1/jobs/{job}/posts/{}/skip", expected.shortcode)
                    || envelope(job, Some(&expected.shortcode), None, body)? != *receipt
                {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
            Self::ProcessingUpgrade(expected) => {
                if path != format!("/api/v1/jobs/{}/processing-upgrade", expected.job_id)
                    || body != &expected.body()?
                    || receipt != &expected.receipt()?
                {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
        };
        expected.validate()?;
        // Route identity belongs only to the envelope. Reject forbidden wire
        // fields before envelope construction can overwrite or discard them.
        PostSealRequest::decode(body.clone())?;
        let job = receipt["job_id"]
            .as_str()
            .and_then(|value| Uuid::parse_str(value).ok())
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        let actual = envelope(job, Some(&expected.shortcode), None, body)?;
        if path != format!("/api/v1/jobs/{job}/posts/{}/seal", expected.shortcode)
            || digest("post.seal", &actual)? != digest("post.seal", receipt)?
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
    pub(super) fn validate_operation(operation: &str, binding: Option<&Self>) -> Result<()> {
        match (operation, binding) {
            ("post.seal", Some(Self::PostSeal(expected))) => expected.validate(),
            ("post.defer", Some(Self::OwnershipSkip(expected))) => expected.validate(),
            ("post.skip", Some(Self::AcquisitionSkip(expected))) => expected.validate(),
            ("job.processing_upgrade", Some(Self::ProcessingUpgrade(expected))) => {
                expected.validate()
            }
            ("post.seal" | "post.skip" | "job.processing_upgrade", None) | (_, Some(_)) => {
                Err(Error::new(Kind::Protocol))
            }
            (_, None) => Ok(()),
        }
    }
    pub(super) fn validate_request(&self, request: &Value, job: &ActiveJob) -> Result<()> {
        let expected = match self {
            Self::PostSeal(expected) => expected,
            Self::OwnershipSkip(expected) => {
                if expected.request(request, job.job_id)?.run_id != job.run_id {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
            Self::AcquisitionSkip(expected) => {
                if expected.request(request, job.job_id)?.run_id != job.run_id {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
            Self::ProcessingUpgrade(expected) => {
                expected.validate()?;
                if expected.job_id != job.job_id
                    || expected.request.previous_run_id != job.run_id
                    || request != &expected.receipt()?
                {
                    return Err(Error::new(Kind::Protocol));
                }
                return Ok(());
            }
        };
        if request["job_id"] != job.job_id.to_string()
            || request["run_id"] != job.run_id.to_string()
            || request["shortcode"] != expected.shortcode
        {
            return Err(Error::new(Kind::Protocol));
        }
        let mut body = request.clone();
        let object = body
            .as_object_mut()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        object.remove("job_id");
        object.remove("shortcode");
        let body = PostSealRequest::decode(body)?;
        // The numbers without a gap, and in order, are part of the contract.
        if body.records() as i64 != expected.expected_assets
            || body.slides.iter().any(|slide| {
                slide.stable_key
                    != format!("instagram:{}:{:04}", expected.shortcode, slide.slide_index)
            })
        {
            return Err(Error::new(Kind::Protocol));
        }
        Ok(())
    }
    pub fn validate_response(&self, value: &Value) -> Result<()> {
        match self {
            Self::PostSeal(expected) => expected.validate_response(value),
            Self::OwnershipSkip(expected) => {
                expected.validate()?;
                let response = PostDeferResponse::decode(value.clone())?;
                if response.shortcode != expected.shortcode
                    || response.state != PostDeferResponseState::OwnershipSkipped
                {
                    return Err(Error::new(Kind::Protocol));
                }
                Ok(())
            }
            Self::AcquisitionSkip(expected) => {
                expected.validate()?;
                let response = PostSkipResponse::decode(value.clone())?;
                if response.shortcode != expected.shortcode
                    || response.state != PostSkipResponseState::AcquisitionSkipped
                {
                    return Err(Error::new(Kind::Protocol));
                }
                Ok(())
            }
            Self::ProcessingUpgrade(expected) => expected.response(value.clone()).map(|_| ()),
        }
    }
}
