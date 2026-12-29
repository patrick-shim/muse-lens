//! The question to the app whether a person is in a photo.
use super::*;

#[derive(serde::Serialize)]
pub(super) struct NativeAnalysisRequest<'a> {
    pub(super) path: &'a Path,
    declared_mime: &'a str,
    pub(super) expected_sha256: &'a str,
    pub(super) expected_byte_size: u64,
    pub(super) policy: &'a AnalysisPolicy,
}
pub fn analysis_request(
    path: &Path,
    mime: &str,
    identity: &ByteIdentity,
    policy: &AnalysisPolicy,
) -> Result<Value> {
    platform::absolute(path)
        .map_err(|error| error.at_local_operation(LocalOperation::OriginalValidation))?;
    identity.validate().map_err(|error| {
        Error::from(error).at_local_operation(LocalOperation::OriginalValidation)
    })?;
    policy
        .validate_supported()
        .map_err(|error| Error::from(error).at_local_operation(LocalOperation::ImageAnalysis))?;
    if path.as_os_str().len() > 4096
        || !matches!(
            mime,
            "image/jpeg" | "image/png" | "image/webp" | "image/avif" | "image/heic" | "image/heif"
        )
    {
        return Err(
            Error::new(Kind::Validation).at_local_operation(LocalOperation::OriginalValidation)
        );
    }
    serde_json::to_value(NativeAnalysisRequest {
        path,
        declared_mime: mime,
        expected_sha256: &identity.sha256,
        expected_byte_size: identity.byte_size,
        policy,
    })
    .map_err(|error| {
        crate::base::error::protocol(error).at_local_operation(LocalOperation::ImageAnalysis)
    })
}
pub(crate) async fn analyze_original(
    pipe: &NativePipe,
    path: &Path,
    mime: &str,
    identity: &ByteIdentity,
    policy: &AnalysisPolicy,
) -> Result<Value> {
    let request = analysis_request(path, mime, identity, policy)?;
    let value = loop {
        let asked = wake::mark();
        let value = pipe
            .request(0, "analyze_image", request.clone(), 600.0)
            .await
            .and_then(|native| strict_json::parse(native.as_bytes(), 1_048_576));
        // A check that the computer slept through says nothing. The next one starts anew.
        let failed = match &value {
            Ok(value) => value["analysis"]["had_error"] != false,
            Err(error) => error.kind == Kind::Analysis,
        };
        if !(failed && wake::since(asked)) {
            break value
                .map_err(|error| error.at_local_operation(LocalOperation::ImageAnalysis))?;
        }
    };
    if value.as_object().is_none_or(|fields| {
        fields.len() != 2 || !fields.contains_key("metadata") || !fields.contains_key("analysis")
    }) {
        return Err(Error::new(Kind::Protocol).at_local_operation(LocalOperation::ImageAnalysis));
    }
    if value["analysis"]["evidence"]["original_sha256"].as_str() != Some(identity.sha256.as_str())
        || value["analysis"]["evidence"]["original_byte_size"].as_u64() != Some(identity.byte_size)
    {
        return Err(
            Error::new(Kind::Protocol).at_local_operation(LocalOperation::OriginalValidation)
        );
    }
    Ok(value)
}
