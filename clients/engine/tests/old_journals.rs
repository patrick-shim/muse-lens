//! Journals that the separate macOS and Windows engines wrote (revision dc667e9)
//! open in the shared engine with every unfinished request and its key.
use muselens_client_engine::{
    app::bootstrap,
    records::{
        journal::{
            AcquisitionSkipExpectation, Journal, OwnershipSkipExpectation, PostSealExpectation,
            ReceiptBinding, envelope,
        },
        saved_runs::{Identity, OwnedRuns},
    },
};
use serde_json::{Value, json};
use uuid::Uuid;

const CAMPAIGN: u8 = 1;
const JOB: u8 = 2;
const RUN: u8 = 3;
const SAVED: u8 = 9;

fn id(number: u8) -> Uuid {
    format!("5a110000-0000-4000-8000-0000000000{number:02}")
        .parse()
        .unwrap()
}
fn leased(more: Value) -> Value {
    let mut body = json!({"run_id":id(RUN),"lease_token":"fixture-only-lease-token-000000000001","fence_generation":1});
    for (key, value) in more.as_object().unwrap() {
        body[key] = value.clone();
    }
    body
}

fn opens(current: &str, saved: &str, skips: bool) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap().join("client");
    bootstrap::private_directory(&root, true).unwrap();
    bootstrap::private_directory(&root.join("saved-runs"), true).unwrap();
    let path = root.join("protocol-outbox.json");
    bootstrap::atomic_private(&path, current.as_bytes(), false).unwrap();
    bootstrap::atomic_private(
        &root.join("saved-runs").join(format!("{}.json", id(SAVED))),
        saved.as_bytes(),
        false,
    )
    .unwrap();

    let journal = Journal::open(path.clone()).unwrap();
    let state = journal.state().unwrap();
    // Whatever else a journal of today holds is not in these: add one that this version wrote.
    assert_eq!(
        serde_json::to_value(&state).unwrap(),
        serde_json::from_str::<Value>(current).unwrap()
    );
    let campaign = state.campaign.clone().unwrap();
    assert_eq!(campaign.campaign_id, id(CAMPAIGN));
    assert_eq!(
        campaign.profile_username.as_deref(),
        Some("current_fixture")
    );
    assert_eq!(campaign.job.unwrap().run_id, id(RUN));

    // The same request finds the key it was first sent with.
    let mut requests = vec![
        ("job.heartbeat", None, leased(json!({})), None),
        (
            "post.seal",
            Some("SealedPost"),
            leased(
                json!({"slides":[{"slide_index":1,"stable_key":"instagram:SealedPost:0001","kind":"photo"}]}),
            ),
            Some(ReceiptBinding::PostSeal(PostSealExpectation {
                post_id: 91,
                shortcode: "SealedPost".into(),
                expected_assets: 1,
            })),
        ),
        (
            "post.defer",
            Some("ForeignPost"),
            leased(json!({"stage":"ownership","reason":"ownership_unverified"})),
            Some(ReceiptBinding::OwnershipSkip(OwnershipSkipExpectation {
                shortcode: "ForeignPost".into(),
            })),
        ),
    ];
    if skips {
        requests.push((
            "post.skip",
            Some("SkippedPost"),
            leased(json!({"stage":"carousel","reason":"carousel_incomplete","attempts":1})),
            Some(ReceiptBinding::AcquisitionSkip(
                AcquisitionSkipExpectation {
                    shortcode: "SkippedPost".into(),
                },
            )),
        ));
    }
    assert_eq!(state.records.len(), requests.len());
    for (operation, shortcode, body, binding) in requests {
        let request = envelope(id(JOB), shortcode, None, &body).unwrap();
        let first = state
            .records
            .iter()
            .find(|record| record.operation == operation)
            .unwrap();
        assert_eq!(
            journal
                .bound_key(id(RUN), operation, &request, binding.as_ref())
                .unwrap(),
            first.request_id
        );
        journal.complete(first.request_id).unwrap();
    }
    assert!(journal.state().unwrap().records.is_empty());
    journal.clear_job(id(CAMPAIGN), id(JOB)).unwrap();
    journal.exhausted(id(CAMPAIGN)).unwrap();
    drop(journal);

    // The saved run takes the place of the finished one.
    let runs = OwnedRuns::acquire(&root).unwrap();
    let snapshot = runs.snapshot().unwrap();
    assert_eq!(snapshot.saved.len(), 1);
    let expected = Identity {
        campaign_id: id(SAVED),
        job_id: None,
    };
    runs.restore(expected, &snapshot.saved[0]).unwrap();
    let snapshot = runs.snapshot().unwrap();
    assert!(expected.matches(&snapshot.current));
    assert!(snapshot.saved.is_empty());
}

#[test]
fn journal_of_the_macos_engine_opens() {
    opens(
        include_str!("journals/macos/current.json"),
        include_str!("journals/macos/saved.json"),
        true,
    );
}

#[test]
fn journal_of_the_windows_engine_opens() {
    opens(
        include_str!("journals/windows/current.json"),
        include_str!("journals/windows/saved.json"),
        false,
    );
}
