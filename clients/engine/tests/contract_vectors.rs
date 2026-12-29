//! Cross-component canonical fixtures are shared data, not a second contract implementation.
use muselens_client_engine::{base::strict_json, records::journal};
use serde_json::Value;
#[test]
fn canonical_and_outbox_vectors_match_server_exactly() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../server/contracts/portable/contract-v1.json"
    ))
    .unwrap();
    for vector in fixture["canonical_vectors"].as_array().unwrap() {
        let text = serde_json::to_vec(&vector["value"]).unwrap();
        let value = strict_json::parse(&text, 1_048_576).unwrap();
        assert_eq!(
            muselens_core::base::canonical::to_string(&value).unwrap(),
            vector["canonical_json"].as_str().unwrap()
        );
        assert_eq!(
            muselens_core::base::canonical::sha256(&value).unwrap(),
            vector["sha256"].as_str().unwrap()
        );
    }
    for vector in fixture["outbox_requests"].as_array().unwrap() {
        assert_eq!(
            journal::digest(vector["operation"].as_str().unwrap(), &vector["request"]).unwrap(),
            vector["sha256"].as_str().unwrap()
        );
    }
}
#[test]
fn processing_receipt_envelopes_bind_route_identities() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../server/contracts/portable/contract-v1.json"
    ))
    .unwrap();
    for vector in fixture["outbox_requests"].as_array().unwrap() {
        let operation = vector["operation"].as_str().unwrap();
        let mut body = vector["request"].clone();
        let job = body
            .as_object_mut()
            .unwrap()
            .remove("job_id")
            .unwrap()
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let asset = body
            .as_object_mut()
            .unwrap()
            .remove("asset_id")
            .and_then(|v| v.as_i64());
        let full = journal::envelope(job, None, asset, &body).unwrap();
        assert_eq!(
            journal::digest(operation, &full).unwrap(),
            vector["sha256"].as_str().unwrap()
        );
        assert_ne!(
            journal::digest(operation, &body).unwrap(),
            vector["sha256"].as_str().unwrap()
        );
    }
}
