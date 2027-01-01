//! What the tests of a campaign have in common.
mod claiming;
mod connecting;
mod end_of_lease;
mod ending;
mod enrolling;
mod failed_pages;
mod going_on;
mod others;
mod posts;
mod receipts;
mod releasing;
mod remedies;
mod unlisted;
mod unread;
mod visits;

use super::*;
use crate::test_http::{Peer, Reply};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub(super) fn job(campaign: Uuid) -> ClaimResponse {
    let mut value = json!(crate::test_http::claim(campaign));
    value["browser"] = json!(BROWSER);
    value["configuration"]["document"]["browser"]["provider"] = json!(BROWSER);
    value["configuration"]["sha256"] =
        json!(muselens_core::base::canonical::sha256(&value["configuration"]["document"]).unwrap());
    ClaimResponse::decode(value).unwrap()
}

pub(super) fn private_fixture() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

pub(super) fn checkpointed_runner(api: ApiClient, journal: Arc<Journal>) -> Runner {
    let (engine, _native) = std::os::unix::net::UnixStream::pair().unwrap();
    let output = rustix::io::dup(&engine).unwrap();
    let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
    Runner {
        awake: Awake::default(),
        restarted: None,
        passed_in_a_row: 0,
        already_asked: false,
        looked_again: None,
        nothing_left: false,
        visit: false,
        unread: Default::default(),
        make_way: MakeWay::later(),
        api,
        runtime: runtime(),
        journal,
        pipe,
        cancel: Cancellation::default(),
        pace: crate::pace::permits::tests::idle(),
        summary: BTreeMap::new(),
    }
}

fn queued_status(job: &ClaimResponse) -> Value {
    json!({"job_id":job.job_id,"campaign_id":job.campaign_id,"state":"queued",
            "browser_sealed":false,"terminal":false,
            "processing":{"succeeded":2,"filtered":1,"pending":0,"failed":0,"total":3}})
}

async fn reclaim_checkpoint(runner: &Runner, job: &ClaimResponse) -> ClaimResponse {
    let body = json!({"capabilities":runner.runtime.capabilities(),"browser_preference":BROWSER,
            "campaign_id":job.campaign_id,"profile_username":job.profile.username,"human_analysis_enabled":true});
    runner
        .api
        .mutation(
            &Mutation {
                journal: &runner.journal,
                run: job.campaign_id,
                operation: "job.claim",
                receipt: &body,
                attempts: 1,
                backoff: 0.0,
                max_backoff: 0.0,
                guard: None,
                response_binding: None,
            },
            "/api/v1/jobs/claim",
            &body,
            true,
            |value| runner.checkpoint_claim(job.campaign_id, value, ClaimContext::Execution),
        )
        .await
        .unwrap()
        .unwrap()
}

pub(super) fn runtime() -> Runtime {
    let m: Value = serde_json::from_str(crate::base::host_files::PROCESSING_MANIFEST).unwrap();
    Runtime {
        name: "Fixture".into(),
        os_version: "fixture".into(),
        readiness: crate::campaign::runtime::Readiness {
            provider: "onnx_cpu".into(),
            model_manifest: m["model_manifest_sha256"].as_str().unwrap().into(),
            detector_version: m["analyzer_version"].as_str().unwrap().into(),
            decision_policy_version: m["decision_policy_version"].as_str().unwrap().into(),
            preprocessing_manifest_sha256: m["preprocessing_manifest_sha256"]
                .as_str()
                .unwrap()
                .into(),
            models: m["model_artifacts"]["models"]
                .as_object()
                .unwrap()
                .values()
                .map(|v| v["model_id"].as_str().unwrap().to_owned())
                .collect(),
        },
    }
}
