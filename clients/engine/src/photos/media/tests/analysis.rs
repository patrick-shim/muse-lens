//! The question to the app whether a person is in a photo.
use super::*;

#[test]
fn analysis_input_uses_validated_existing_original_identity() {
    let identity = hash_bytes(b"original fixture").unwrap();
    let policy =
        AnalysisPolicy::create_person_only(muselens_core::photos::media::PersonFilter::default())
            .unwrap();
    let path = Path::new("/private/tmp/owned-original/media.part");
    let request = analysis_request(path, "image/png", &identity, &policy).unwrap();
    assert_eq!(request.as_object().unwrap().len(), 5);
    assert_eq!(request["expected_sha256"], identity.sha256);
    assert_eq!(
        request["expected_byte_size"].as_u64(),
        Some(identity.byte_size)
    );
    assert!(!request["expected_byte_size"].is_f64());
    for (size, sha256) in [
        (0, identity.sha256.clone()),
        (
            muselens_core::photos::media::MAX_IMAGE_BYTES + 1,
            identity.sha256.clone(),
        ),
        (identity.byte_size, "a".repeat(63)),
        (identity.byte_size, "A".repeat(64)),
    ] {
        let invalid = ByteIdentity {
            byte_size: size,
            sha256,
            ..identity.clone()
        };
        let error = analysis_request(path, "image/png", &invalid, &policy).unwrap_err();
        assert_eq!(error.kind, Kind::Protocol);
        assert_local_refusal(
            &error,
            "original_validation",
            &[path.to_str().unwrap(), &invalid.sha256],
        );
    }
    assert!(
        analysis_request(
            Path::new("/private/tmp/./media.part"),
            "image/png",
            &identity,
            &policy
        )
        .is_err()
    );
    assert!(analysis_request(path, "text/plain", &identity, &policy).is_err());
    let mut invalid_policy = policy.clone();
    invalid_policy.analyzer_version = "https://private.invalid/?token=fixture-secret".into();
    let error = analysis_request(path, "image/png", &identity, &invalid_policy).unwrap_err();
    assert_eq!(error.kind, Kind::Protocol);
    assert_local_refusal(
        &error,
        "image_analysis",
        &[
            path.to_str().unwrap(),
            &invalid_policy.analyzer_version,
            &identity.sha256,
        ],
    );
}

#[tokio::test]
async fn native_reply_must_prove_the_exact_requested_original_bytes() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let identity = hash_bytes(b"immutable original fixture").unwrap();
    let policy =
        AnalysisPolicy::create_person_only(muselens_core::photos::media::PersonFilter::default())
            .unwrap();
    let evidence =
        json!({"original_sha256": identity.sha256, "original_byte_size": identity.byte_size});
    let mut wrong_hash = evidence.clone();
    wrong_hash["original_sha256"] = json!("0".repeat(64));
    let mut wrong_size = evidence.clone();
    wrong_size["original_byte_size"] = json!(identity.byte_size + 1);
    let mut coerced_size = evidence.clone();
    coerced_size["original_byte_size"] = json!(identity.byte_size as f64);
    let mut missing = evidence.clone();
    missing.as_object_mut().unwrap().remove("original_sha256");
    let reply = |proof| json!({"metadata":{}, "analysis":{"evidence":proof}});
    let mut malformed = reply(evidence.clone());
    malformed["unexpected"] = json!("https://private.invalid/?token=fixture-secret");
    for (reply, operation) in [
        (reply(evidence), None),
        (reply(wrong_hash), Some("original_validation")),
        (reply(wrong_size), Some("original_validation")),
        (reply(coerced_size), Some("original_validation")),
        (reply(missing), Some("original_validation")),
        (malformed, Some("image_analysis")),
    ] {
        let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
        native.set_nonblocking(true).unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let expected = identity.clone();
        let native = tokio::spawn(async move {
            let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(request["op"], "analyze_image");
            assert_eq!(request["generation"], 0);
            assert_eq!(request["args"].as_object().unwrap().len(), 5);
            assert_eq!(request["args"]["expected_sha256"], expected.sha256);
            assert_eq!(
                request["args"]["expected_byte_size"].as_u64(),
                Some(expected.byte_size)
            );
            let reply = reply.to_string();
            let mut frame = serde_json::to_vec(&json!({
                "v":1, "type":"response", "id":request["id"], "generation":0, "ok":true, "result":reply
            })).unwrap();
            frame.push(b'\n');
            reader.get_mut().write_all(&frame).await.unwrap();
        });
        let result = analyze_original(
            &pipe,
            Path::new("/private/tmp/owned-original/media.part"),
            "image/png",
            &identity,
            &policy,
        )
        .await;
        assert_eq!(result.is_ok(), operation.is_none());
        if let Some(operation) = operation {
            let error = result.err().unwrap();
            assert_eq!(error.kind, Kind::Protocol);
            assert_local_refusal(
                &error,
                operation,
                &[
                    "/private/tmp/owned-original/media.part",
                    &identity.sha256,
                    "https://private.invalid/",
                    "fixture-secret",
                ],
            );
        }
        native.await.unwrap();
    }
}
