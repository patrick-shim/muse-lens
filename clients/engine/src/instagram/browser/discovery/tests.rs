//! The posts that are left and the passes that are closed, without a browser.
use super::*;
use crate::{
    test_http::{Peer, Reply, claim},
    waiting::cancellation::Cancellation,
};
use std::{os::unix::fs::PermissionsExt, sync::Arc};

#[tokio::test]
async fn membership_ignore_reuse_accepts_later_verified_evidence_without_reacquisition() {
    for (contract, membership) in [
        (2, "verified"),
        (2, "unresolved"),
        (1, "verified"),
        (1, "unresolved"),
    ] {
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let mut job = claim(Uuid::new_v4());
        job.post_skip_contract = Some(contract);
        let journal = Arc::new(
            Journal::open(root.path().canonicalize().unwrap().join("journal.json")).unwrap(),
        );
        journal
            .begin(
                job.campaign_id,
                Some(job.profile.username.clone()),
                &"a".repeat(64),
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
        let peer=Peer::start(vec![
            Reply::Json(200,json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at})),
            Reply::Json(200,json!({"job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                "scope_total":1,"history_terminal_count":0,"coverage_closed":true,"unresolved_count":0,
                "next_after_post_id":null,"acquisition_skipped_count":1,"posts":[{"post_id":1,"shortcode":"Remembered",
                "canonical_url":"https://www.instagram.com/p/Remembered/","discovery_position":1,"membership_state":membership,
                "acquisition_skipped":true,"skip_stage":"membership","skip_reason":"membership_unverified"}]})),
        ],Uuid::new_v4()).await;
        let mut lease = Lease::start(
            peer.client.clone(),
            job.clone(),
            journal,
            Cancellation::default(),
            0,
            0.0,
            0.0,
        )
        .await
        .unwrap();
        match read_worklist(&peer.client, &job, &lease, true, true, Vec::new()).await {
            Ok(work) => {
                assert_eq!(contract, 2);
                assert_eq!(work.acquisition_skipped.len(), 1);
                assert!(work.shortcodes.is_empty());
                assert!(work.membership_skip_candidates.is_empty());
                assert_eq!(work.unresolved_count, 0);
            }
            Err(error) => {
                assert_eq!(contract, 1);
                assert_eq!(error.kind, Kind::Protocol);
            }
        }
        lease.stop().await.unwrap();
        assert_eq!(peer.finish().await.len(), 2);
    }
}

#[tokio::test]
async fn finite_scope_finalization_preserves_independent_passes_and_unresolved_gate() {
    for unresolved in [0, 1] {
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let job = claim(Uuid::new_v4());
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        journal
            .begin(
                job.campaign_id,
                Some(job.profile.username.clone()),
                &"a".repeat(64),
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
        let mut replies = vec![Reply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        )];
        if unresolved == 0 {
            replies.extend([
                Reply::Json(
                    200,
                    json!({"accepted":[],"scan_state":"reload_required","duplicate":false}),
                ),
                Reply::Json(
                    200,
                    json!({"accepted":[],"scan_state":"closed","duplicate":false}),
                ),
            ]);
        }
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
        crate::waiting::wake::testing::count_turns();
        let (engine, _host) = std::os::unix::net::UnixStream::pair().unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let reloads = [Uuid::new_v4(), Uuid::new_v4()];
        let mut discovered = Discovery {
            shortcodes: vec!["Verified".into()],
            ownership_skip_candidates: Vec::new(),
            membership_skip_candidates: Vec::new(),
            ownership_skipped: Vec::new(),
            acquisition_skipped: Vec::new(),
            reached_end: true,
            scope_total: 1,
            shown_total: 0,
            history_terminal: 0,
            coverage_closed: false,
            unresolved_count: unresolved,
            passes: vec![
                PassClosure {
                    mode: "full_rescan".into(),
                    pass: 1,
                    reload: Some(reloads[0]),
                    sequence: 4,
                    coverage_incomplete: false,
                },
                PassClosure {
                    mode: "full_rescan".into(),
                    pass: 2,
                    reload: Some(reloads[1]),
                    sequence: 3,
                    coverage_incomplete: false,
                },
            ],
        };
        let result = close(
            &mut discovered,
            &peer.client,
            &job,
            &journal,
            &Settings::fixture(),
            &lease,
            &pipe,
        )
        .await;
        if unresolved == 0 {
            result.unwrap();
            assert!(discovered.coverage_closed);
        } else {
            assert_eq!(result.unwrap_err().kind, Kind::IncompleteWork);
            assert!(!discovered.coverage_closed);
        }
        lease.stop().await.unwrap();
        let requests = peer.finish().await;
        assert_eq!(requests.len(), if unresolved == 0 { 3 } else { 1 });
        for (index, request) in requests.iter().skip(1).enumerate() {
            assert_eq!(request.body["scan"]["pass_number"], index + 1);
            assert_eq!(request.body["scan"]["reload_id"], json!(reloads[index]));
            assert_eq!(
                request.body["scan"]["batch_sequence"],
                if index == 0 { 4 } else { 3 }
            );
            assert_eq!(request.body["scan"]["final_batch"], true);
        }
    }
}

#[tokio::test]
async fn finite_scope_header_is_context_and_primary_coverage_is_explicit() {
    for (mode, pass, _header, open) in [
        ("full_rescan", 1, Some(76), false),
        ("full_rescan", 2, Some(72), false),
        ("bootstrap", 1, None, false),
        ("bootstrap", 1, Some(797), true),
    ] {
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
        let job = claim(Uuid::new_v4());
        journal
            .begin(
                job.campaign_id,
                Some(job.profile.username.clone()),
                &"a".repeat(64),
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
        let state = if open {
            "accepting"
        } else if mode == "full_rescan" && pass == 1 {
            "reload_required"
        } else {
            "closed"
        };
        let peer = Peer::start(
            vec![
                Reply::Json(
                    200,
                    json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
                ),
                Reply::Json(
                    200,
                    json!({"accepted":[],"scan_state":state,"duplicate":false}),
                ),
            ],
            Uuid::new_v4(),
        )
        .await;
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
        let response = send(
            &peer.client,
            &job,
            &journal,
            &Settings::fixture(),
            &lease,
            Batch {
                mode,
                pass,
                reload: (mode == "full_rescan").then(Uuid::new_v4),
                sequence: 1,
                observations: &[],
                final_batch: !open,
                reached_end: true,
                coverage_incomplete: open,
                restart_checkpoint: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(response.scan_state.as_str(), state);
        lease.stop().await.unwrap();
        let requests = peer.finish().await;
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].body["scan"]["coverage_incomplete"], open);
        assert_eq!(requests[1].body["scan"]["reached_end"], true);
        assert!(journal.state().unwrap().records.is_empty());
    }
}

#[test]
fn finite_scope_candidates_preserve_order_and_only_promote() {
    let grid = |verified: bool| Grid {
        observations: vec![Observation {
            shortcode: "Ordinary".into(),
            pin_state: "unpinned".into(),
            position: 2,
            membership_state: MembershipState::Verified,
        }],
        unresolved_members: if verified {
            vec![]
        } else {
            vec![Observation {
                shortcode: "Candidate".into(),
                pin_state: "unknown".into(),
                position: 1,
                membership_state: MembershipState::Unresolved,
            }]
        },
        coverage_incomplete: false,
        profile_post_count: Some(3),
        height: 1000.0,
        scroll: 0.0,
        viewport: 800.0,
        max_scroll: 200.0,
        bottom: false,
        membership_candidates: vec![],
        membership_candidates_capped: false,
    };
    let mut pass = PassObservations::default();
    pass.observe(&grid(false), 0, false);
    assert_eq!(
        pass.posts
            .iter()
            .map(|p| p.shortcode.as_str())
            .collect::<Vec<_>>(),
        vec!["Candidate", "Ordinary"]
    );
    let mut promoted = grid(true);
    promoted.observations.insert(
        0,
        Observation {
            shortcode: "Candidate".into(),
            pin_state: "unpinned".into(),
            position: 1,
            membership_state: MembershipState::Verified,
        },
    );
    pass.observe(&promoted, 0, false);
    pass.observe(&grid(false), 0, false);
    assert_eq!(pass.posts[0].membership_state, MembershipState::Verified);
    assert_eq!(pass.posts[0].position, 1);
}
