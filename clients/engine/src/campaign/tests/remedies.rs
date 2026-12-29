//! Work that leads nowhere makes room for new work without the owner.
use super::*;
use crate::campaign::remedies::Remedy;

pub(super) fn kept(all: bool) -> (tempfile::TempDir, Arc<Journal>, ClaimResponse) {
    let root = private_fixture();
    let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
    let job = job(Uuid::new_v4());
    let profile = (!all).then(|| job.profile.username.clone());
    let manifest = &runtime().readiness.model_manifest;
    journal.begin(job.campaign_id, profile, manifest).unwrap();
    journal
        .checkpoint(job.campaign_id, job.job_id, job.run_id, Utc::now())
        .unwrap();
    (root, journal, job)
}
fn ended(job: &ClaimResponse, state: &str) -> Reply {
    let mut status = queued_status(job);
    status["state"] = json!(state);
    status["terminal"] = json!(true);
    Reply::Json(200, status)
}
fn refused(status: u16, code: &str) -> Reply {
    Reply::Json(status, json!({"code":code,"message":"Fixture refusal."}))
}
pub(super) fn online() -> Reply {
    let now = Utc::now().to_rfc3339();
    Reply::Json(
        200,
        json!({"agent_status":"online","protocol_version":1,"server_time":now}),
    )
}
pub(super) fn nothing_left() -> Reply {
    Reply::Raw(204, "application/json", b"")
}

/// What the claims named after the run was over, and how it ended.
async fn goes(
    before: Vec<Reply>,
    by_owner: bool,
    anew: bool,
) -> (Vec<(Value, Value)>, Result<()>, Arc<Journal>, ClaimResponse) {
    let (root, journal, job) = kept(false);
    let mut replies: Vec<Reply> = before
        .into_iter()
        .map(|reply| match reply {
            // The fixture of another job stands for this one.
            Reply::Json(status, mut body) if body.get("job_id").is_some() => {
                body["job_id"] = json!(job.job_id);
                body["campaign_id"] = json!(job.campaign_id);
                Reply::Json(status, body)
            }
            reply => reply,
        })
        .collect();
    if anew {
        replies.extend([online(), nothing_left()]);
    }
    let peer = Peer::start(replies, Uuid::new_v4()).await;
    let mut runner = checkpointed_runner(peer.client.clone(), journal.clone());
    let (engine, _host) = std::os::unix::net::UnixStream::pair().unwrap();
    let output = rustix::io::dup(&engine).unwrap();
    runner.pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
    let staging = root.path().join("staging");
    let done = runner
        .campaign_or_anew(None, None, &staging, None, (true, by_owner))
        .await;
    let claims = peer
        .finish()
        .await
        .into_iter()
        .filter(|request| request.path == "/api/v1/jobs/claim")
        .map(|request| {
            let body = &request.body;
            (
                body["campaign_id"].clone(),
                body["profile_username"].clone(),
            )
        })
        .collect();
    // Without the folder nothing is left to look at, so it goes only now.
    drop(root);
    (claims, done, journal, job)
}

#[tokio::test]
async fn whatever_the_server_says_of_kept_work_the_profile_is_collected() {
    let other = job(Uuid::new_v4());
    let queued = || Reply::Json(200, queued_status(&other));
    for (before, by_owner) in [
        // The job failed for good, or the owner takes up what was cancelled.
        (vec![ended(&other, "failed")], true),
        (vec![ended(&other, "failed")], false),
        (vec![ended(&other, "cancelled")], true),
        // The server does not know it, as after an older backup of its database.
        (vec![refused(404, "not_found")], true),
        // It is there, and the claim is refused for a reason that no wait takes away.
        (vec![queued(), online(), refused(409, "conflict")], true),
        (vec![queued(), online(), refused(409, "conflict")], false),
        (
            vec![
                queued(),
                online(),
                refused(409, "processing_upgrade_required"),
            ],
            true,
        ),
        (
            vec![queued(), online(), refused(409, "profile_already_queued")],
            true,
        ),
    ] {
        let (claims, done, _, job) = goes(before, by_owner, true).await;
        done.unwrap();
        let (campaign, profile) = claims.last().unwrap();
        assert_ne!(*campaign, json!(job.campaign_id));
        assert_eq!(*profile, json!(job.profile.username));
    }
}

#[tokio::test]
async fn what_the_owner_decided_is_left_as_it_is() {
    let other = job(Uuid::new_v4());
    let paused = || {
        let mut status = queued_status(&other);
        status["state"] = json!("paused");
        Reply::Json(200, status)
    };
    let queued = || Reply::Json(200, queued_status(&other));
    for (before, by_owner, kind) in [
        // Cancelled while it waited to go on by itself.
        (
            vec![ended(&other, "cancelled")],
            false,
            Kind::CancelledRecovery,
        ),
        (vec![paused()], true, Kind::Conflict),
        (
            vec![queued(), online(), refused(409, "claim_archive_disabled")],
            true,
            Kind::Conflict,
        ),
    ] {
        let (_, done, _, _) = goes(before, by_owner, false).await;
        assert_eq!(done.unwrap_err().kind, kind);
    }
}

/// The code of all of these is the same `conflict`, and only what stands beside it tells them apart.
#[tokio::test]
async fn a_refused_claim_goes_as_the_server_says() {
    use muselens_core::base::refusals::Refusal;
    let other = job(Uuid::new_v4());
    let queued = || Reply::Json(200, queued_status(&other));
    let (claims, done, _, job) = goes(
        vec![
            queued(),
            online(),
            Reply::Refused(409, Refusal::RunOfAnother),
        ],
        true,
        true,
    )
    .await;
    done.unwrap();
    assert_eq!(claims.len(), 2);
    assert_ne!(claims[1].0, json!(job.campaign_id));
    // Only too early, so the very same work is asked for again.
    let (claims, done, _, job) = goes(
        vec![
            queued(),
            online(),
            Reply::Refused(409, Refusal::ChangedMeanwhile),
            queued(),
            Reply::Refused(409, Refusal::ArchiveOff),
        ],
        true,
        false,
    )
    .await;
    assert_eq!(done.unwrap_err().kind, Kind::Conflict);
    assert_eq!(claims.len(), 2);
    assert_eq!(claims[1].0, json!(job.campaign_id));
    // Nobody but the owner can help, so nothing is begun anew.
    let (claims, done, _, _) = goes(
        vec![
            queued(),
            online(),
            Reply::Refused(409, Refusal::ProfileFolderless),
        ],
        true,
        false,
    )
    .await;
    assert_eq!(done.unwrap_err().remedy(true), Remedy::Tell);
    assert_eq!(claims.len(), 1);
}

#[test]
fn a_page_or_a_rest_never_makes_a_run_begin_anew() {
    use crate::base::error::GridRouteRefusal;
    for error in [
        Error::new(Kind::Validation),
        Error::new(Kind::Protocol),
        Error::grid_route_refusal(GridRouteRefusal::Observation),
        Error::new(Kind::Restriction),
        Error::new(Kind::RateLimited),
        Error::http(409, "claim_paused".into()).at_operation("job.claim"),
        Error::http(409, "claim_profile_unavailable".into()).at_operation("job.claim"),
        Error::http(504, "request_timeout".into()).at_operation("job.claim"),
        Error::http(502, "bad_gateway".into()).at_operation("job.claim"),
    ] {
        assert_eq!(error.remedy(true), Remedy::Tell, "{error:?}");
    }
}

#[tokio::test]
async fn a_run_of_all_leaves_what_one_profile_refuses_and_goes_on() {
    let refused = || Error::http(409, "conflict".into()).at_operation("job.complete");
    let broken_page = Error::new(Kind::PostFailureCeiling);
    for (all, passed, error, passes) in [
        (true, 0, refused(), true),
        (true, 0, Error::new(Kind::IncompleteWork), true),
        (true, 4, Error::new(Kind::IncompleteWork), true),
        (true, 0, broken_page.clone(), true),
        // The next profile is refused as well, so it is not the profile.
        (true, 1, refused(), false),
        (true, 1, broken_page.clone(), false),
        (true, 5, Error::new(Kind::IncompleteWork), false),
        // The owner chose this profile and hears of it.
        (false, 0, refused(), false),
        (false, 0, Error::new(Kind::IncompleteWork), false),
        // These hold for every profile.
        (true, 0, Error::new(Kind::RateLimited), false),
        (true, 0, Error::new(Kind::Restriction), false),
        (true, 0, Error::new(Kind::Login), false),
        (true, 0, Error::new(Kind::StorageAway), false),
        (true, 0, Error::new(Kind::Protocol), false),
    ] {
        let (_root, journal, _) = kept(all);
        let peer = Peer::start(vec![], Uuid::new_v4()).await;
        let mut runner = checkpointed_runner(peer.client.clone(), journal);
        runner.passed_in_a_row = passed;
        assert_eq!(
            runner.passes_over(&error),
            passes,
            "{all} {passed} {error:?}"
        );
    }
}

#[tokio::test]
async fn the_server_hears_which_runs_are_kept_here_only_when_that_is_sure() {
    for (all, saved, told) in [
        (true, None, Some(1)),
        (true, Some(format!("{}.json", Uuid::new_v4())), Some(2)),
        // A file that nobody can name: a run that is left out would be ended.
        (true, Some("strange".into()), None),
        (false, None, None),
    ] {
        let (root, journal, job) = kept(all);
        if let Some(name) = &saved {
            use std::os::unix::fs::PermissionsExt;
            let folder = root.path().join("saved-runs");
            std::fs::create_dir(&folder).unwrap();
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::write(folder.join(name), b"{}").unwrap();
        }
        let peer = Peer::start(
            vec![
                Reply::Json(200, queued_status(&job)),
                online(),
                nothing_left(),
            ],
            Uuid::new_v4(),
        )
        .await;
        let mut runner = checkpointed_runner(peer.client.clone(), journal);
        let staging = root.path().join("staging");
        let _ = runner.campaign(None, None, &staging, None, true).await;
        let claims = peer.seen();
        let claim = claims
            .iter()
            .find(|request| request.path == "/api/v1/jobs/claim")
            .unwrap();
        let campaigns = &claim.body["capabilities"]["kept_campaigns"];
        assert_eq!(campaigns.as_array().map(Vec::len), told, "{all} {saved:?}");
        if told.is_some() {
            let own = json!(job.campaign_id);
            assert!(campaigns.as_array().unwrap().contains(&own));
        }
    }
}

#[test]
fn trouble_of_the_server_is_asked_again_whatever_it_is_called() {
    let of = |status| Error::http(status, "a_name_from_tomorrow".into()).kind;
    assert_eq!(of(500), Kind::Service);
    assert_eq!(of(503), Kind::Service);
    assert_eq!(of(409), Kind::Protocol);
}

/// Its jobs were ended on the server, or each of its profiles was collected alone since.
#[tokio::test]
async fn a_run_that_has_nothing_left_on_the_server_is_no_finished_collection() {
    for (by_owner, all, done) in [
        (true, false, false),
        (true, true, false),
        (false, false, false),
        // Its last job came to its end while nobody looked.
        (true, true, true),
        (false, true, true),
    ] {
        let (root, journal, job) = kept(all);
        let mut replies = vec![online(), nothing_left()];
        if done {
            replies.insert(0, ended(&job, "succeeded"));
        } else {
            journal.clear_job(job.campaign_id, job.job_id).unwrap();
        }
        if by_owner {
            replies.extend([online(), nothing_left()]);
        }
        let peer = Peer::start(replies, Uuid::new_v4()).await;
        let mut runner = checkpointed_runner(peer.client.clone(), journal);
        let (engine, _host) = std::os::unix::net::UnixStream::pair().unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        runner.pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        runner
            .campaign_or_anew(
                None,
                None,
                &root.path().join("staging"),
                None,
                (true, by_owner),
            )
            .await
            .unwrap();
        let claims: Vec<Value> = peer
            .finish()
            .await
            .into_iter()
            .filter(|request| request.path == "/api/v1/jobs/claim")
            .map(|request| request.body)
            .collect();
        assert_eq!(claims[0]["campaign_id"], json!(job.campaign_id));
        assert_eq!(claims.len(), if by_owner { 2 } else { 1 });
        if let Some(anew) = claims.get(1) {
            assert_ne!(anew["campaign_id"], claims[0]["campaign_id"]);
            assert_eq!(anew["profile_username"], claims[0]["profile_username"]);
        }
    }
}
