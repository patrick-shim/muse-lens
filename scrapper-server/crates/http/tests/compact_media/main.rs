//! Disconnected compact API/worker qualification with synthetic original bytes.
#![cfg(feature = "integration-tests")]
mod arrivals;
mod before;
mod support;
use axum::{body::Body, http::StatusCode};
use scrapper_core::{
    canonical,
    contracts::{Validate, media::CaptionCompleteRequest},
    media::AnalysisDecision,
};
use scrapper_media::bytes::hash_bytes;
use serde_json::json;
use sqlx::Row;
use support::{Harness, PRIVATE_HOST, lease, png, request};
use uuid::Uuid;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn compact_media_publication_contract() {
    let h = Harness::new().await;
    let client = h.downloader().await;
    let mut worker = h.worker();
    worker.start().await.expect("Native fixture worker start");
    h.api(
        "GET",
        &format!("/api/v1/agents/{}/status", client.id),
        Some(&client.token),
        None,
        None,
    )
    .await
    .expect(StatusCode::OK);
    let claim = h.claim(&client).await;
    h.discover(&client, &claim, &["KEEP"]).await;
    h.inspect(&client, &claim, "KEEP").await;
    let job = claim["job_id"].as_str().unwrap();
    let payload = png([20, 80, 180, 255]);
    let identity = hash_bytes(&payload).unwrap();
    let (receipt, descriptor, report) = h
        .analyze(&client, &claim, "KEEP", &payload, AnalysisDecision::Human)
        .await;
    assert_eq!(receipt["state"], "verifying_existing");
    assert!(worker.process_one().await.unwrap());
    let receipt = h.receipt(&client, &claim, &receipt["receipt_id"]).await;
    assert_eq!(receipt["state"], "awaiting_upload");
    let mut declaration = descriptor;
    for (key, value) in lease(&claim).as_object().unwrap() {
        declaration[key] = value.clone();
    }
    declaration["receipt_id"] = receipt["receipt_id"].clone();
    declaration["report_id"] = json!(report.report_id);
    let initialized = h
        .api(
            "POST",
            &format!("/api/v1/jobs/{job}/uploads/init"),
            Some(&client.token),
            Some(Uuid::new_v4()),
            Some(declaration),
        )
        .await;
    initialized.expect(StatusCode::OK);
    let upload = initialized.json();
    let upload_id = upload["upload_id"].as_str().unwrap();
    let key = Uuid::new_v4();
    let headers = vec![
        ("authorization", format!("Bearer {}", client.token)),
        ("idempotency-key", key.to_string()),
        ("x-job-id", job.into()),
        ("x-run-id", claim["run_id"].as_str().unwrap().into()),
        (
            "x-lease-token",
            claim["lease_token"].as_str().unwrap().into(),
        ),
        ("x-fence-generation", claim["fence_generation"].to_string()),
        ("content-length", payload.len().to_string()),
        ("content-type", "image/png".into()),
        ("x-content-sha256", identity.sha256.clone()),
    ];
    let broken = futures_util::stream::iter(vec![
        Ok::<bytes::Bytes, std::io::Error>(bytes::Bytes::copy_from_slice(&payload[..8])),
        Err(std::io::Error::other("synthetic transport interruption")),
    ]);
    let interrupted = request(
        &h.api,
        "PUT",
        &format!("/api/v1/uploads/{upload_id}/content"),
        PRIVATE_HOST,
        &headers,
        Body::from_stream(broken),
    )
    .await;
    assert!(interrupted.status.is_client_error());
    let stored = request(
        &h.api,
        "PUT",
        &format!("/api/v1/uploads/{upload_id}/content"),
        PRIVATE_HOST,
        &headers,
        Body::from(payload.clone()),
    )
    .await;
    stored.expect(StatusCode::OK);
    assert_eq!(stored.json()["state"], "staged");
    assert_ne!(
        h.receipt(&client, &claim, &receipt["receipt_id"]).await["state"],
        "retained"
    );
    let duplicate = request(
        &h.api,
        "PUT",
        &format!("/api/v1/uploads/{upload_id}/content"),
        PRIVATE_HOST,
        &headers,
        Body::from(payload.clone()),
    )
    .await;
    duplicate.expect(StatusCode::OK);
    let mut replay = stored.json();
    replay["duplicate"] = json!(true);
    assert_eq!(duplicate.json(), replay);
    h.complete(&client, &claim).await;
    assert!(
        !h.terminal(&client, &claim).await["terminal"]
            .as_bool()
            .unwrap()
    );
    assert!(worker.process_one().await.unwrap());
    let final_state = h.terminal(&client, &claim).await;
    assert_eq!(final_state["state"], "succeeded");
    assert!(final_state["terminal"].as_bool().unwrap());
    let retained = h.receipt(&client, &claim, &receipt["receipt_id"]).await;
    assert_eq!(retained["state"], "retained");
    assert_eq!(retained["verification_origin"], "archive_file");
    let version = retained["verified_file_version_id"].as_i64().unwrap();
    let proof=sqlx::query("SELECT p.id,p.sha256,p.sha512,p.blake3,l.filename,l.relative_directory FROM library.events e JOIN library.photo_locations l ON l.id=e.location_id JOIN library.photos p ON p.id=e.file_id WHERE e.event_type='file_version' AND (e.detail->>'id')::bigint=$1").bind(version).fetch_one(h.pool()).await.unwrap();
    let published = std::fs::read(
        h.archive_root
            .join(proof.get::<String, _>("relative_directory"))
            .join(proof.get::<String, _>("filename")),
    )
    .unwrap();
    assert_eq!(published, payload);
    let independently_hashed = hash_bytes(&published).unwrap();
    assert_eq!(independently_hashed.byte_size, identity.byte_size);
    assert_eq!(
        independently_hashed.sha256,
        proof.get::<String, _>("sha256")
    );
    assert_eq!(
        independently_hashed.sha512,
        proof.get::<String, _>("sha512")
    );
    assert_eq!(
        independently_hashed.blake3,
        proof.get::<String, _>("blake3")
    );
    let decoded = image::load_from_memory(&published).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (3, 2));
    let second = h.claim(&client).await;
    h.discover(&client, &second, &["KEEP", "DUPLICATE"]).await;
    h.inspect(&client, &second, "DUPLICATE").await;
    let (adoption, _, _) = h
        .analyze(
            &client,
            &second,
            "DUPLICATE",
            &payload,
            AnalysisDecision::Human,
        )
        .await;
    assert!(worker.process_one().await.unwrap());
    let adopted = h.receipt(&client, &second, &adoption["receipt_id"]).await;
    assert_eq!(adopted["state"], "retained");
    assert!(adopted["upload_id"].is_null());
    assert_eq!(adopted["verification_origin"], "archive_file");
    h.complete(&client, &second).await;
    worker.process_one().await.unwrap();
    assert_eq!(h.terminal(&client, &second).await["state"], "succeeded");

    let caption_request = json!({"receipt_id":receipt["receipt_id"],"version_id":version,"identity":identity,"provider":"ollama","model":"fixture","prompt_revision":"fixture-v1"});
    let caption_claim = h
        .api(
            "POST",
            "/api/v1/captions/claim",
            Some(&client.token),
            Some(Uuid::new_v4()),
            Some(caption_request.clone()),
        )
        .await;
    caption_claim.expect(StatusCode::OK);
    let caption = "A synthetic blue image. 픽스처 캡션.";
    let completion = json!({"receipt_id":receipt["receipt_id"],"version_id":version,"attempt":caption_claim.json()["attempt"],"caption":caption});
    let completion_key = Uuid::new_v4();
    let complete = h
        .api(
            "POST",
            "/api/v1/captions/complete",
            Some(&client.token),
            Some(completion_key),
            Some(completion.clone()),
        )
        .await;
    complete.expect(StatusCode::OK);
    let replay = h
        .api(
            "POST",
            "/api/v1/captions/complete",
            Some(&client.token),
            Some(completion_key),
            Some(completion.clone()),
        )
        .await;
    replay.expect(StatusCode::OK);
    assert_eq!(replay.json(), complete.json());
    let typed = CaptionCompleteRequest::decode(completion.clone()).unwrap();
    let digest = canonical::request_digest("caption.complete", &typed).unwrap();
    let reconcile=h.api("POST","/api/v1/idempotency/reconcile",Some(&client.token),None,Some(json!({"request_id":completion_key,"operation":"caption.complete","request_sha256":hex::encode(digest)}))).await;
    reconcile.expect(StatusCode::OK);
    assert_eq!(reconcile.json()["found"], true);
    assert_eq!(reconcile.json()["response_body"], complete.json());
    let mut changed = completion;
    changed["caption"] = json!("Changed synthetic text.");
    h.api(
        "POST",
        "/api/v1/captions/complete",
        Some(&client.token),
        Some(completion_key),
        Some(changed),
    )
    .await
    .expect(StatusCode::CONFLICT);
    let subsequent = h
        .api(
            "POST",
            "/api/v1/captions/claim",
            Some(&client.token),
            Some(Uuid::new_v4()),
            Some(caption_request),
        )
        .await;
    subsequent.expect(StatusCode::OK);
    assert!(subsequent.json()["attempt"].is_null());
    assert_eq!(
        subsequent.json()["existing_caption_id"],
        complete.json()["caption_id"]
    );
    let stored: (String, i64) =
        sqlx::query_as("SELECT min(caption),count(*) FROM library.captions WHERE file_id=$1")
            .bind(proof.get::<i64, _>("id"))
            .fetch_one(h.pool())
            .await
            .unwrap();
    assert_eq!(stored, (caption.into(), 1));
    let uploads: i64 =
        sqlx::query_scalar("SELECT count(*) FROM library.processing_tasks WHERE kind='upload'")
            .fetch_one(h.pool())
            .await
            .unwrap();
    assert_eq!(uploads, 1);
    assert_eq!(
        std::fs::read_dir(h.archive_root.join("Photos"))
            .unwrap()
            .count(),
        1
    );
    for shard in std::fs::read_dir(&h.staging_root).unwrap() {
        assert!(
            std::fs::read_dir(shard.unwrap().path())
                .unwrap()
                .next()
                .is_none()
        );
    }
    let shape:(i64,i64)=sqlx::query_as("SELECT count(*) FILTER(WHERE n.nspname='library'),count(*) FILTER(WHERE n.nspname IN ('instagram_control','instagram_ingest','media_catalog')) FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE c.relkind IN ('r','p')").fetch_one(h.pool()).await.unwrap();
    assert_eq!(shape, (18, 0));
    drop(worker);
    let root = h.files.path().to_path_buf();
    drop(h.api);
    h.pool.close().await;
    h.files.close().unwrap();
    assert!(!root.exists());
}
