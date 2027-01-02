//! The person check of a download against a detector and a server that are both invented.
use crate::{
    app::pipe::NativePipe,
    base::error::{Error, Kind, Result},
    instagram::browser::workflow,
    pace::settings::Settings,
    photos::media::{Fetched, PhotoProcessing},
    records::journal::Journal,
    server::lease::Lease,
    test_http::{Observation, Peer, Reply, claim},
    waiting::cancellation::Cancellation,
};
use muselens_core::{
    base::canonical,
    contracts::jobs::ClaimResponse,
    photos::media::{
        AnalysisPolicy, AssetDescriptor, AssetReceiptSnapshot, ByteIdentity, PersonFilter,
        ReceiptState,
    },
};
use serde_json::{Value, json};
use std::{collections::VecDeque, os::unix::fs::PermissionsExt, sync::Arc};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use uuid::Uuid;

const PHOTO: &[u8] = b"\xff\xd8\xffan invented photo";

/// One answer of the detector.
#[derive(Clone, Copy, Debug)]
enum Answer {
    /// It works and this is the best score.
    Score(f64),
    /// The same after more time than the server gets for the photo afterwards.
    Late(f64),
    /// The photo was read, but the check itself failed.
    Failed,
    /// Nothing at all could be said, not even that the photo can be read.
    Refused,
}
use Answer::{Failed, Late, Refused, Score};

fn two_values() -> AnalysisPolicy {
    AnalysisPolicy::create_with_uncertain(PersonFilter {
        uncertain_threshold: Some(0.2),
        ..PersonFilter::default()
    })
    .unwrap()
}
fn one_value() -> AnalysisPolicy {
    AnalysisPolicy::create_person_only(PersonFilter::default()).unwrap()
}

/// Answers for the photo and, separately, for every other picture. The last one repeats.
struct Detector {
    photo: VecDeque<Answer>,
    others: VecDeque<Answer>,
}
impl Detector {
    fn next(answers: &mut VecDeque<Answer>) -> Answer {
        if answers.len() > 1 {
            answers.pop_front().unwrap()
        } else {
            answers[0]
        }
    }
    async fn reply(&mut self, args: &Value) -> Option<String> {
        // What the real one requires of every request.
        let bytes = std::fs::read(args["path"].as_str().unwrap()).unwrap();
        let identity = crate::base::hash::hash_bytes(&bytes).unwrap();
        assert_eq!(args["expected_sha256"], identity.sha256);
        assert_eq!(args["expected_byte_size"], identity.byte_size);
        let policy: AnalysisPolicy = serde_json::from_value(args["policy"].clone()).unwrap();
        policy.validate_supported().unwrap();
        let answer = Self::next(if bytes == PHOTO {
            &mut self.photo
        } else {
            assert_eq!(args["declared_mime"], "image/png");
            &mut self.others
        });
        let answer = if let Late(score) = answer {
            tokio::time::pause();
            tokio::time::advance(std::time::Duration::from_secs(61)).await;
            tokio::time::resume();
            // The lease is renewed now, before the photo goes on.
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            Score(score)
        } else {
            answer
        };
        let filter = policy.person_filter.as_ref().unwrap();
        let (decision, had_error) = match answer {
            Refused => return None,
            Late(_) => unreachable!(),
            Failed => ("uncertain", true),
            Score(score) if score >= filter.confidence_threshold => ("human", false),
            Score(score) if filter.uncertain_threshold.is_some_and(|low| score >= low) => {
                ("uncertain", false)
            }
            Score(_) => ("no_human", false),
        };
        let format = if bytes == PHOTO {
            json!({"width":4,"height":3,"format":"JPEG","mime_type":"image/jpeg","file_suffix":".jpg"})
        } else {
            json!({"width":4,"height":3,"format":"PNG","mime_type":"image/png","file_suffix":".png"})
        };
        Some(
            json!({"metadata":format,"analysis":{
                "decision":decision,"had_error":had_error,
                "policy_sha256":policy.policy_sha256,
                "model_manifest_sha256":policy.model_manifest_sha256,
                "analyzer_version":policy.analyzer_version,
                "decision_policy_version":policy.decision_policy_version,
                "runtime_provider":"onnx_cpu","runtime_versions":{},
                "evidence":{"original_sha256":identity.sha256,"original_byte_size":identity.byte_size,
                    "components":[{"state":if had_error {"error"} else {"ok"},"decision":decision,
                        "error_type":if had_error {json!("native_inference_failed")} else {Value::Null}}]},
            }})
            .to_string(),
        )
    }
}

fn receipt(
    job: &ClaimResponse,
    identity: &ByteIdentity,
    state: ReceiptState,
    report: Option<String>,
) -> Value {
    json!(AssetReceiptSnapshot {
        contract_version: 1,
        receipt_id: "11111111-2222-4333-8444-555555555555".into(),
        job_id: job.job_id.to_string(),
        asset_id: 7,
        state,
        action: state.action(),
        byte_identity: identity.clone(),
        report_id: report,
        upload_id: None,
        verified_file_version_id: None,
        verification_origin: None,
        replayed: false,
    })
}

struct Outcome {
    result: Result<AssetReceiptSnapshot>,
    requests: Vec<Observation>,
    /// The pictures the detector was asked about: true for the photo.
    asked: Vec<bool>,
}
impl Outcome {
    fn state(&self) -> ReceiptState {
        self.result.as_ref().unwrap().state
    }
    fn error(&self) -> &Error {
        self.result.as_ref().unwrap_err()
    }
    /// The report that reached the server.
    fn analysis(&self) -> Option<&Value> {
        self.requests
            .iter()
            .find(|request| request.path.ends_with("/analysis"))
            .map(|request| &request.body["report"]["analysis"])
    }
}

/// One download from its check to the answer of the server.
async fn download(
    policy: &AnalysisPolicy,
    preflight: ReceiptState,
    photo: &[Answer],
    others: &[Answer],
) -> Outcome {
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/private/tmp")
        .unwrap();
    let path = root.path().canonicalize().unwrap();
    let staging = path.join("staging");
    crate::app::bootstrap::private_directory(&staging, true).unwrap();
    let mut job = claim(Uuid::new_v4());
    job.configuration.document["processing"] = json!(policy);
    job.configuration.sha256 = canonical::sha256(&job.configuration.document).unwrap();
    let journal = Arc::new(Journal::open(path.join("journal.json")).unwrap());
    journal
        .begin(
            job.campaign_id,
            Some(job.profile.username.clone()),
            &policy.model_manifest_sha256,
        )
        .unwrap();
    journal
        .checkpoint(
            job.campaign_id,
            job.job_id,
            job.run_id,
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let identity = crate::base::hash::hash_bytes(PHOTO).unwrap();
    // The server refuses or accepts by the same rule as in production.
    // It looks for a kept photo in the archive first and is asked again for the result.
    let decided = |human: bool| {
        if human {
            ReceiptState::VerifyingExisting
        } else {
            ReceiptState::Filtered
        }
    };
    let report = Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!(
            "instagram-report:11111111-2222-4333-8444-555555555555:{}:{}",
            identity.sha256, policy.policy_sha256
        )
        .as_bytes(),
    )
    .to_string();
    let answer = |kept| {
        Reply::Json(
            200,
            receipt(&job, &identity, decided(kept), Some(report.clone())),
        )
    };
    let saved = match photo.last() {
        Some(Score(score) | Late(score)) => {
            let filter = policy.person_filter.as_ref().unwrap();
            *score
                >= filter
                    .uncertain_threshold
                    .unwrap_or(filter.confidence_threshold)
        }
        _ => true,
    };
    let mut replies = vec![
        Reply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        ),
        Reply::Json(200, receipt(&job, &identity, preflight, None)),
    ];
    replies.extend([
        answer(saved),
        Reply::Json(
            200,
            receipt(
                &job,
                &identity,
                ReceiptState::AwaitingUpload,
                Some(report.clone()),
            ),
        ),
    ]);
    let peer = Peer::start(replies, Uuid::new_v4()).await;
    let mut lease = Lease::start(
        peer.client.clone(),
        job.clone(),
        journal.clone(),
        Cancellation::default(),
        0,
        0.0,
        0.0,
    )
    .await
    .unwrap();

    let (engine, native) = std::os::unix::net::UnixStream::pair().unwrap();
    native.set_nonblocking(true).unwrap();
    let output = rustix::io::dup(&engine).unwrap();
    let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
    let mut detector = Detector {
        photo: photo.iter().copied().collect(),
        others: others.iter().copied().collect(),
    };
    let native = tokio::spawn(async move {
        let mut reader = BufReader::new(tokio::net::UnixStream::from_std(native).unwrap());
        let mut asked = Vec::new();
        let mut line = String::new();
        while reader.read_line(&mut line).await.unwrap() > 0 {
            let frame: Value = serde_json::from_str(&line).unwrap();
            line.clear();
            if frame["type"] != "request" {
                continue;
            }
            assert_eq!(frame["op"], "analyze_image");
            asked.push(frame["args"]["declared_mime"] == "image/jpeg");
            let mut reply = json!({"v":1,"type":"response","id":frame["id"],"generation":0});
            match detector.reply(&frame["args"]).await {
                Some(result) => {
                    reply["ok"] = json!(true);
                    reply["result"] = json!(result);
                }
                None => {
                    reply["ok"] = json!(false);
                    reply["code"] = json!("processing_failed");
                }
            }
            let reply = format!("{reply}\n");
            reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
        }
        asked
    });
    let fetched = Fetched::invented(&staging, PHOTO).unwrap();
    let descriptor: AssetDescriptor = serde_json::from_value(json!({
        "post_shortcode":"Invented","slide_index":1,"stable_key":"slide:1","provider_media_id":null,
        "kind":"photo","declared_byte_size":PHOTO.len(),"declared_content_type":"image/jpeg",
        "file_suffix":".jpg","source_url_sha256":null,"source_host":null,"source_path":null,
        "observed_at":"2026-12-27T00:00:00Z","carousel_complete":true,"expected_assets":1
    }))
    .unwrap();
    let settings = Settings::fixture();
    let result = PhotoProcessing {
        api: &peer.client,
        job: &job,
        journal: &journal,
        lease: &lease,
        pipe: &pipe,
        settings: &settings,
        descriptor: &descriptor,
        fetched: &fetched,
    }
    .process()
    .await;
    drop(fetched);
    // Neither the photo nor the picture that tests the detector stays behind.
    assert!(std::fs::read_dir(&staging).unwrap().next().is_none());
    lease.stop().await.unwrap();
    drop(pipe);
    let asked = native.await.unwrap();
    if photo.iter().any(|answer| matches!(answer, Late(_))) {
        let beats = peer.later_beats.load(std::sync::atomic::Ordering::SeqCst);
        assert!(beats > 0, "the lease was not renewed");
    }
    let requests = peer.seen();
    Outcome {
        result,
        requests,
        asked,
    }
}

#[tokio::test]
async fn two_values_save_a_person_and_an_uncertain_photo_and_refuse_the_rest() {
    for (score, decision, state) in [
        (0.1, "no_human", ReceiptState::Filtered),
        (0.2, "uncertain", ReceiptState::AwaitingUpload),
        (0.3, "uncertain", ReceiptState::AwaitingUpload),
        (0.4, "human", ReceiptState::AwaitingUpload),
        (0.9, "human", ReceiptState::AwaitingUpload),
    ] {
        let outcome = download(
            &two_values(),
            ReceiptState::AwaitingAnalysis,
            &[Score(score)],
            &[Refused],
        )
        .await;
        assert_eq!(outcome.state(), state, "{score}");
        let analysis = outcome.analysis().unwrap();
        assert_eq!(analysis["decision"], decision, "{score}");
        assert_eq!(analysis["had_error"], false);
        assert_eq!(
            analysis["decision_policy_version"],
            "person-or-uncertain-confidence-v3"
        );
        assert_eq!(outcome.asked, [true]);
    }
}

#[tokio::test]
async fn a_photo_that_the_server_gave_up_is_only_left_out() {
    for (state, set_aside) in [
        (ReceiptState::DeferredError, false),
        (ReceiptState::Quarantined, true),
    ] {
        let outcome = download(&two_values(), state, &[], &[]).await;
        assert!(outcome.error().is_refused_photo(), "{state:?}");
        assert_eq!(outcome.error().is_photo_set_aside(), set_aside);
        assert!(outcome.analysis().is_none());
        assert!(outcome.asked.is_empty());
    }
}

#[tokio::test]
async fn one_value_still_refuses_what_is_below_it_and_asks_once() {
    for (score, decision, state) in [
        (0.3, "no_human", ReceiptState::Filtered),
        (0.4, "human", ReceiptState::AwaitingUpload),
    ] {
        let outcome = download(
            &one_value(),
            ReceiptState::AwaitingAnalysis,
            &[Score(score)],
            &[Refused],
        )
        .await;
        assert_eq!(outcome.state(), state);
        assert_eq!(outcome.analysis().unwrap()["decision"], decision);
        assert_eq!(outcome.asked, [true]);
    }
    let outcome = download(
        &one_value(),
        ReceiptState::AwaitingAnalysis,
        &[Failed],
        &[Score(0.0)],
    )
    .await;
    assert!(outcome.error().is_analysis_input_failure());
    assert!(outcome.analysis().is_none());
    assert_eq!(outcome.asked, [true]);
}

#[tokio::test]
async fn a_photo_that_cannot_be_judged_is_saved_as_uncertain_while_the_detector_works() {
    let outcome = download(
        &two_values(),
        ReceiptState::AwaitingAnalysis,
        &[Failed],
        &[Score(0.0)],
    )
    .await;
    assert_eq!(outcome.state(), ReceiptState::AwaitingUpload);
    let analysis = outcome.analysis().unwrap();
    assert_eq!(analysis["decision"], "uncertain");
    assert_eq!(analysis["had_error"], true);
    assert_eq!(
        analysis["evidence"]["components"][0]["error_type"],
        "native_inference_failed"
    );
    assert_eq!(outcome.asked, [true, false, true, false, true, false]);
}

#[tokio::test]
async fn a_check_that_works_again_decides() {
    for (score, decision) in [(0.1, "no_human"), (0.3, "uncertain"), (0.9, "human")] {
        let outcome = download(
            &two_values(),
            ReceiptState::AwaitingAnalysis,
            &[Failed, Score(score)],
            &[Score(0.0)],
        )
        .await;
        let analysis = outcome.analysis().unwrap();
        assert_eq!(analysis["decision"], decision);
        assert_eq!(analysis["had_error"], false);
        assert_eq!(outcome.asked, [true, false, true]);
    }
}

#[tokio::test]
async fn a_short_fault_of_the_detector_is_tried_again_before_the_run_pauses() {
    let outcome = download(
        &two_values(),
        ReceiptState::AwaitingAnalysis,
        &[Failed, Score(0.9)],
        &[Failed],
    )
    .await;
    assert_eq!(outcome.state(), ReceiptState::AwaitingUpload);
    assert_eq!(outcome.analysis().unwrap()["decision"], "human");
    assert_eq!(outcome.asked, [true, false, true]);
}

#[tokio::test]
async fn a_slow_check_leaves_the_server_its_time_to_answer() {
    for policy in [one_value(), two_values()] {
        let outcome = download(
            &policy,
            ReceiptState::AwaitingAnalysis,
            &[Late(0.9)],
            &[Refused],
        )
        .await;
        assert_eq!(outcome.state(), ReceiptState::AwaitingUpload);
    }
}

#[tokio::test]
async fn a_detector_that_does_not_work_pauses_and_judges_nothing() {
    for (photo, others, asked) in [
        (&[Failed][..], &[Failed][..], 6),
        (&[Failed], &[Refused], 6),
        (&[Refused], &[Refused], 6),
        // It stopped working after the first photo test.
        (&[Failed], &[Score(0.0), Failed], 6),
        (&[Failed], &[Score(0.0), Score(0.0), Failed], 6),
        // Three failures, but not each beside a detector that works.
        (&[Failed], &[Failed, Score(0.0)], 6),
    ] {
        let outcome = download(&two_values(), ReceiptState::AwaitingAnalysis, photo, others).await;
        let error = outcome.error();
        assert!(error.is_person_check_unavailable(), "{photo:?} {others:?}");
        // The run pauses instead of opening the next post.
        assert!(workflow::recoverable(error).is_none());
        assert!(workflow::permanent_skip(error).is_none());
        assert!(outcome.analysis().is_none());
        assert_eq!(outcome.asked.len(), asked);
    }
}

#[tokio::test]
async fn a_photo_that_cannot_be_read_stays_for_later_and_is_never_uncertain() {
    let outcome = download(
        &two_values(),
        ReceiptState::AwaitingAnalysis,
        &[Refused],
        &[Score(0.0)],
    )
    .await;
    assert_eq!(outcome.error().kind, Kind::Analysis);
    assert!(workflow::recoverable(outcome.error()).is_some());
    assert!(workflow::permanent_skip(outcome.error()).is_none());
    assert!(outcome.analysis().is_none());
    assert_eq!(outcome.asked, [true, false]);
}
