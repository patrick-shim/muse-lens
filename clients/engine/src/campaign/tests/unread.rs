//! Answers of the server that this app cannot read. Nobody but the two programs is to blame, and
//! none of them may be asked for without an end.
use super::{
    remedies::{kept, nothing_left, online},
    *,
};
use crate::test_http::Observation;
use muselens_core::base::situations::Situation;

const CODE: &str = "RetainedPost";

/// The same claim with one value that no contract allows.
fn unfit(job: &ClaimResponse) -> Value {
    let mut claim = json!(job);
    claim["profile"]["id"] = json!(-1);
    claim
}
fn versions() -> Reply {
    Reply::Json(
        200,
        json!({"make_way":false,"contract":{"number":3,"accepts_from":1}}),
    )
}
/// What `/idempotency/reconcile` says of a request that was answered with `body`.
fn settled(asked: &Observation, body: Value) -> Reply {
    let mut answer = asked.body.clone();
    answer["found"] = json!(true);
    answer["response_status"] = json!(200);
    answer["response_body"] = body;
    Reply::Json(200, answer)
}
async fn runs(
    journal: Arc<Journal>,
    root: &Path,
    reply: impl FnMut(&Observation) -> Reply + Send + 'static,
) -> (Result<()>, Vec<Observation>) {
    let peer = Peer::answering(Uuid::new_v4(), reply).await;
    let mut runner = checkpointed_runner(peer.client.clone(), journal);
    runner.make_way = MakeWay::asking();
    let (engine, host) = std::os::unix::net::UnixStream::pair().unwrap();
    let output = rustix::io::dup(&engine).unwrap();
    runner.pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
    let app = tokio::spawn(window(host));
    let staging = root.join("staging");
    let done = runner
        .campaign_or_anew(None, None, &staging, None, (true, false))
        .await;
    app.abort();
    (done, peer.finish().await)
}
fn places(seen: &[Observation], ends: &str) -> Vec<usize> {
    let mut found = Vec::new();
    for (place, asked) in seen.iter().enumerate() {
        if asked.path.ends_with(ends) {
            found.push(place);
        }
    }
    found
}

#[tokio::test]
async fn a_claim_that_cannot_be_read_is_let_go_and_tried_once_more() {
    for unfit_ones in [1, 9] {
        let (root, journal, job) = kept(false);
        let (given, mut claims) = (job.clone(), 0);
        let (done, seen) = runs(journal, root.path(), move |asked| {
            match asked.path.rsplit('/').next().unwrap() {
                "status" => Reply::Json(200, queued_status(&given)),
                "heartbeat" => online(),
                "updates" => versions(),
                "release" => Reply::Json(200, json!({"status":"queued"})),
                "claim" => {
                    claims += 1;
                    if claims > unfit_ones {
                        nothing_left()
                    } else {
                        Reply::Json(200, unfit(&given))
                    }
                }
                other => panic!("{other}"),
            }
        })
        .await;
        let (claims, releases) = (places(&seen, "/claim"), places(&seen, "/release"));
        assert_eq!(claims.len(), 2);
        // Before the next claim, which would else hear that another computer is at work.
        assert_eq!(releases.len(), 1);
        assert!((claims[0]..claims[1]).contains(&releases[0]));
        let released = &seen[releases[0]];
        assert!(released.path.contains(&job.job_id.to_string()));
        for (field, value) in lease_body(&job).as_object().unwrap() {
            assert_eq!(released.body[field], *value, "{field}");
        }
        if unfit_ones == 1 {
            done.unwrap();
        } else {
            let error = done.unwrap_err();
            assert_eq!(error.situation(), Situation::ServerUnread);
            assert_eq!(
                error.misfit(),
                Some("ClaimResponse.profile.id:exclusiveMinimum")
            );
        }
    }
}

/// The server keeps it as it is, so it would stand in the way at every start.
#[tokio::test]
async fn a_kept_answer_that_cannot_be_read_makes_way_for_a_new_run() {
    let (root, journal, job) = kept(false);
    journal
        .key(job.campaign_id, "job.claim", &json!({"fixture":true}))
        .unwrap();
    let given = job.clone();
    let (done, seen) = runs(journal.clone(), root.path(), move |asked| {
        match asked.path.rsplit('/').next().unwrap() {
            "reconcile" => settled(asked, unfit(&given)),
            "heartbeat" => online(),
            "updates" => versions(),
            "release" => Reply::Json(200, json!({"status":"queued"})),
            "claim" => nothing_left(),
            other => panic!("{other}"),
        }
    })
    .await;
    done.unwrap();
    assert_eq!(places(&seen, "/reconcile").len(), 1);
    let claims = places(&seen, "/claim");
    assert_eq!(claims.len(), 1);
    assert_ne!(seen[claims[0]].body["campaign_id"], json!(job.campaign_id));
    assert!(journal.state().unwrap().records.is_empty());
}

/// The page is never opened, so its window only begins and ends.
async fn window(host: std::os::unix::net::UnixStream) {
    host.set_nonblocking(true).unwrap();
    let mut reader = BufReader::new(tokio::net::UnixStream::from_std(host).unwrap());
    let mut line = String::new();
    while reader.read_line(&mut line).await.unwrap() != 0 {
        let frame: Value = serde_json::from_str(&line).unwrap();
        line.clear();
        if frame["type"] == "request" {
            let result = if frame["op"] == "begin" {
                "ready"
            } else {
                "closed"
            };
            let reply = json!({"v":1,"type":"response","id":frame["id"],
                "generation":frame["generation"],"ok":true,"result":result});
            let reply = format!("{reply}\n");
            reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
        }
    }
}

/// How the work on the posts of `job` ends, and what the server is told then.
async fn works(
    worklist: Value,
    resume: impl Fn() -> Reply + Send + 'static,
    status: Value,
) -> (Error, bool, bool, Vec<Observation>) {
    let (root, journal, mut job) = kept(false);
    job.resume_discovery = serde_json::from_value(
        json!({"mode":"bootstrap","state":"closed","reached_end":true,"passes":[]}),
    )
    .unwrap();
    let given = job.clone();
    let of_job = move |mut value: Value| {
        value["job_id"] = json!(given.job_id);
        value
    };
    let lease = job.clone();
    let peer = Peer::answering(Uuid::new_v4(), move |asked| {
        let answer = match asked.path.rsplit('/').next().unwrap() {
            "heartbeat" => {
                json!({"cancel_requested":false,"lease_expires_at":lease.lease_expires_at})
            }
            "worklist" => {
                let mut list = of_job(worklist.clone());
                list["run_id"] = json!(lease.run_id);
                list["fence_generation"] = json!(lease.fence_generation);
                list
            }
            "resume" => return resume(),
            "defer" => {
                let post = asked.path.rsplit('/').nth(1).unwrap();
                json!({"post_id":1,"shortcode":post,"state":"deferred_error"})
            }
            "status" => {
                let mut status = of_job(status.clone());
                status["campaign_id"] = json!(lease.campaign_id);
                status
            }
            "release" => json!({"status":"queued"}),
            other => panic!("{other}"),
        };
        Reply::Json(200, answer)
    })
    .await;
    let (engine, host) = std::os::unix::net::UnixStream::pair().unwrap();
    let output = rustix::io::dup(&engine).unwrap();
    let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
    let app = tokio::spawn(window(host));
    let mut runner = Runner {
        pipe,
        ..checkpointed_runner(peer.client.clone(), journal)
    };
    let downloader = media::Downloader::new().unwrap();
    let ended = runner.job(&job, root.path(), &downloader).await;
    let error = ended.unwrap_err();
    let again = runner.looks_again(job.job_id, &error);
    runner.looked_again = Some(job.job_id);
    let endless = runner.looks_again(job.job_id, &error);
    app.abort();
    (error, again, endless, peer.seen())
}
fn list() -> Value {
    json!({"scope_total":1,"history_terminal_count":0,"ownership_skipped_count":0,"acquisition_skipped_count":0,"coverage_closed":true,"unresolved_count":0,
        "next_after_post_id":null,"posts":[{"post_id":1,"shortcode":CODE,
            "canonical_url":format!("https://www.instagram.com/p/{CODE}/"),
            "discovery_position":1,"membership_state":"verified"}]})
}
fn status() -> Value {
    json!({"state":"running","browser_sealed":false,"terminal":false,
        "processing":{"succeeded":1,"filtered":0,"pending":0,"failed":0,"total":1}})
}

#[tokio::test]
async fn a_list_that_cannot_be_read_gives_the_job_back_and_is_asked_for_once_more() {
    let mut worklist = list();
    worklist["posts"][0]["discovery_position"] = json!(-1);
    let (error, again, endless, seen) =
        works(worklist, || panic!("no post is known"), status()).await;
    let place = "JobWorklistResponse.posts.0.discovery_position:minimum";
    assert_eq!(error.situation(), Situation::ServerUnread);
    assert_eq!(error.misfit(), Some(place));
    let told = error.diagnostic();
    assert!(
        told.contains("job.worklist") && told.contains(place),
        "{told}"
    );
    assert!(again && !endless);
    assert_eq!(places(&seen, "/release").len(), 1);
    assert!(places(&seen, "/fail").is_empty());
}

#[tokio::test]
async fn a_post_that_the_app_cannot_read_is_left_and_instagram_is_not_blamed() {
    let resume = json!({"shortcode":CODE,"post_id":-1,"carousel_complete":true,
        "date_action":"process","expected_assets":1,"terminal_for_job":true,
        "slides":[{"slide_index":1,"stable_key":"instagram:RetainedPost:0001",
            "kind":"photo","state":"retained"}]});
    // The counts are only shown, so this one stands in nobody's way.
    let mut unread_counts = status();
    unread_counts["processing"]["total"] = json!(-1);
    let resume = move || Reply::Json(200, resume.clone());
    let (error, again, _, seen) = works(list(), resume, unread_counts).await;
    assert_eq!(error.kind, Kind::IncompleteWork, "{error}");
    assert_eq!(error.situation(), Situation::ServerUnread);
    assert_eq!(
        error.misfit(),
        Some("PostResumeResponse.post_id:exclusiveMinimum")
    );
    assert!(error.diagnostic().contains("post.resume"));
    assert!(!again && !error.is_page_changed());
    assert_eq!(places(&seen, "/resume").len(), 1);
    assert_eq!(places(&seen, "/defer").len(), 1);
    assert_eq!(places(&seen, "/release").len(), 1);
}

/// Not one page of Instagram was opened for them, so it cannot have changed.
#[tokio::test]
async fn posts_that_the_server_refuses_one_after_the_other_are_told_as_that() {
    use muselens_core::base::refusals::Refusal;
    let of_before = || Reply::Json(409, json!({"code":"conflict","message":"Fixture refusal."}));
    let refusals: [fn() -> Reply; 2] = [|| Reply::Refused(409, Refusal::PostClosed), of_before];
    for refuses in refusals {
        let mut worklist = list();
        let posts = (1..=12).map(|at| {
            let code = format!("RetainedPost{at}");
            json!({"post_id":at,"shortcode":code,"discovery_position":at,
                "canonical_url":format!("https://www.instagram.com/p/{code}/"),
                "membership_state":"verified"})
        });
        worklist["posts"] = posts.collect();
        worklist["scope_total"] = json!(12);
        // Nothing of the profile was counted yet.
        let mut status = status();
        status["processing"] = json!({"succeeded":0,"filtered":0,"pending":0,"failed":0,"total":0});
        let (error, again, _, seen) = works(worklist, refuses, status).await;
        assert_eq!(error.kind, Kind::PostFailureCeiling, "{error}");
        assert!(!error.is_page_changed() && !again);
        assert_eq!(error.situation(), Situation::ServerDisagrees);
        assert!(error.diagnostic().contains("post.resume"), "{error}");
        assert!(places(&seen, "/resume").len() < 12);
        assert_eq!(places(&seen, "/release").len(), 1);
    }
}

/// The pages had a part in it, whichever of them came last.
#[test]
fn only_a_row_of_nothing_but_refusals_is_told_as_refused_by_the_server() {
    let refused = || Error::http(409, "conflict".to_owned()).at_operation("post.resume");
    let page = || Error::new(Kind::Media);
    for (row, situation) in [
        (
            [refused(), refused(), refused()],
            Situation::ServerDisagrees,
        ),
        ([page(), page(), refused()], Situation::PostsUnread),
        ([page(), refused(), refused()], Situation::PostsUnread),
        ([refused(), refused(), page()], Situation::PostsUnread),
    ] {
        let mut failed = failure::Row::default();
        failed.add(&row[0], 3).unwrap();
        failed.add(&row[1], 3).unwrap();
        let end = failed.add(&row[2], 3).unwrap_err();
        assert_eq!(end.kind, Kind::PostFailureCeiling);
        assert_eq!(end.situation(), situation);
    }
}

#[test]
fn posts_that_no_answer_tells_about_end_as_that_and_only_in_their_own_job() {
    let bad = json!({"status":7});
    let answer = crate::server::api::typed::<JobStatusResponse>(Some(bad))
        .err()
        .unwrap();
    let answer = answer.at_operation("post.inspect");
    let unread = failure::Unread::default();
    assert_eq!(unread.left_some().situation(), Situation::PostsUnread);
    unread.heard(&Error::new(Kind::Media));
    assert_eq!(unread.left_some().situation(), Situation::PostsUnread);
    unread.heard(&answer);
    assert_eq!(unread.left_some().situation(), Situation::ServerUnread);
    unread.next_job(Uuid::nil());
    assert_eq!(unread.left_some().situation(), Situation::PostsUnread);
    let ceiling = Error::new(Kind::PostFailureCeiling).because_of(&answer);
    assert_eq!(ceiling.situation(), Situation::ServerUnread);
}

/// The first of two profiles has a post of which the answer cannot be read.
#[tokio::test]
async fn a_run_of_all_ends_well_beside_a_post_that_no_answer_tells_about() {
    let whole = json!({"shortcode":CODE,"post_id":1,"carousel_complete":true,
        "date_action":"process","expected_assets":1,"terminal_for_job":true,
        "slides":[{"slide_index":1,"stable_key":"instagram:RetainedPost:0001",
            "kind":"photo","state":"retained"}]});
    let mut unfit = whole.clone();
    unfit["post_id"] = json!(-1);
    // Not even JSON, or about a post that nobody asked for.
    let mut other = whole.clone();
    other["shortcode"] = json!("AnotherPost");
    for bad in [None, Some(unfit), Some(other)] {
        let (root, journal, _) = kept(true);
        let campaign = journal.state().unwrap().campaign.unwrap();
        let first = campaign.job.unwrap().job_id;
        journal.clear_job(campaign.campaign_id, first).unwrap();
        let whole = whole.clone();
        let mut jobs = [job(campaign.campaign_id), job(campaign.campaign_id)];
        for (job, name) in jobs.iter_mut().zip(["sample.one", "sample.two"]) {
            job.profile.username = name.into();
            job.profile.folder = name.into();
            job.resume_discovery = serde_json::from_value(
                json!({"mode":"bootstrap","state":"closed","reached_end":true,"passes":[]}),
            )
            .unwrap();
        }
        let names = jobs.each_ref().map(|job| job.job_id.to_string());
        let (mut claims, mut states) = (0, ["running"; 2]);
        let (done, seen) = runs(journal.clone(), root.path(), move |asked| {
            let at = names.iter().position(|id| asked.path.contains(id));
            let what = asked.path.rsplit('/').next().unwrap();
            let answer = match (what, at) {
                ("updates", _) => return versions(),
                ("heartbeat", None) => return online(),
                ("claim", _) => {
                    claims += 1;
                    let Some(job) = jobs.get(claims - 1) else {
                        return nothing_left();
                    };
                    json!(job)
                }
                ("heartbeat", Some(at)) => {
                    json!({"cancel_requested":false,"lease_expires_at":jobs[at].lease_expires_at})
                }
                ("worklist", Some(at)) => {
                    let mut list = list();
                    list["job_id"] = json!(jobs[at].job_id);
                    list["run_id"] = json!(jobs[at].run_id);
                    list["fence_generation"] = json!(jobs[at].fence_generation);
                    list
                }
                ("resume", Some(0)) => match &bad {
                    None => return Reply::Raw(200, "application/json", b"no answer"),
                    Some(bad) => bad.clone(),
                },
                ("resume", _) => whole.clone(),
                ("defer", _) => json!({"post_id":1,"shortcode":CODE,"state":"deferred_error"}),
                ("fail", Some(at)) => {
                    states[at] = "failed";
                    json!({"status":"failed"})
                }
                ("complete", Some(at)) => {
                    states[at] = "succeeded";
                    json!({"status":"processing"})
                }
                ("status", Some(at)) => {
                    let mut status = status();
                    status["job_id"] = json!(jobs[at].job_id);
                    status["campaign_id"] = json!(jobs[at].campaign_id);
                    status["state"] = json!(states[at]);
                    status["terminal"] = json!(states[at] != "running");
                    status["browser_sealed"] = json!(states[at] == "succeeded");
                    status
                }
                (other, _) => panic!("{other}"),
            };
            Reply::Json(200, answer)
        })
        .await;
        done.unwrap();
        let claims = places(&seen, "/claim");
        assert_eq!(claims.len(), 3);
        for claim in claims {
            let of = &seen[claim].body["campaign_id"];
            assert_eq!(*of, json!(campaign.campaign_id));
        }
        assert_eq!(places(&seen, "/fail").len(), 1);
        assert_eq!(places(&seen, "/complete").len(), 1);
        let left = journal.state().unwrap();
        assert!(left.records.is_empty() && left.campaign.is_none());
    }
}

/// An app of before left the record, or the program was ended right after the answer.
#[tokio::test]
async fn a_kept_answer_about_a_post_or_this_computer_costs_no_run() {
    for operation in ["post.resume", "post.inspect", "agent.heartbeat"] {
        let (root, journal, job) = kept(false);
        let of = if operation == "agent.heartbeat" {
            job.campaign_id
        } else {
            job.run_id
        };
        let asked = json!({"fixture":true});
        journal.key(of, operation, &asked).unwrap();
        let given = job.clone();
        let (done, seen) = runs(journal.clone(), root.path(), move |asked| {
            match asked.path.rsplit('/').next().unwrap() {
                "reconcile" => settled(asked, json!({"post_id":-1})),
                "status" => {
                    let mut status = queued_status(&given);
                    status["state"] = json!("succeeded");
                    status["terminal"] = json!(true);
                    Reply::Json(200, status)
                }
                "heartbeat" => online(),
                "updates" => versions(),
                "claim" => nothing_left(),
                other => panic!("{other}"),
            }
        })
        .await;
        done.unwrap();
        let claims = places(&seen, "/claim");
        assert_eq!(claims.len(), 1, "{operation}");
        let of = &seen[claims[0]].body["campaign_id"];
        assert_eq!(*of, json!(job.campaign_id), "{operation}");
        assert!(journal.state().unwrap().records.is_empty());
    }
}

/// The server took the end of a post or of the whole work, and its answer cannot be read any more.
/// The state of the job says what became of it, so the run goes on.
#[tokio::test]
async fn a_kept_answer_about_an_end_costs_no_run() {
    use crate::records::journal::{PostSealExpectation, ReceiptBinding};
    let binding = ReceiptBinding::PostSeal(PostSealExpectation {
        post_id: 1,
        shortcode: CODE.into(),
        expected_assets: 1,
    });
    for operation in ["post.seal", "job.browser_seal"] {
        let (root, journal, job) = kept(false);
        if operation == "post.seal" {
            let mut body = lease_body(&job);
            body["slides"] = json!([{"slide_index":1,"kind":"photo",
                "stable_key":"instagram:RetainedPost:0001"}]);
            let asked = envelope(job.job_id, Some(CODE), None, &body).unwrap();
            journal
                .bound_key(job.run_id, operation, &asked, Some(&binding))
                .unwrap();
        } else {
            let asked = json!({"fixture":true});
            journal.key(job.run_id, operation, &asked).unwrap();
        }
        let given = job.clone();
        let (done, seen) = runs(journal.clone(), root.path(), move |asked| {
            match asked.path.rsplit('/').next().unwrap() {
                "reconcile" => settled(asked, json!({"status":7})),
                "status" => {
                    let mut status = queued_status(&given);
                    status["state"] = json!("succeeded");
                    status["terminal"] = json!(true);
                    Reply::Json(200, status)
                }
                "heartbeat" => online(),
                "updates" => versions(),
                "claim" => nothing_left(),
                other => panic!("{other}"),
            }
        })
        .await;
        done.unwrap();
        let asked = |what| places(&seen, what)[0];
        assert!(asked("/reconcile") < asked("/status"), "{operation}");
        // No new run took the place of this one.
        let claims = places(&seen, "/claim");
        assert_eq!(claims.len(), 1, "{operation}");
        let of = &seen[claims[0]].body["campaign_id"];
        assert_eq!(*of, json!(job.campaign_id), "{operation}");
        assert!(journal.state().unwrap().records.is_empty());
    }
}

/// An app of before let the job go and kept what it had asked about it.
#[tokio::test]
async fn a_kept_answer_of_a_job_that_was_let_go_costs_no_run() {
    for goes_on in [false, true] {
        let (root, journal, job) = kept(true);
        let asked = json!({"fixture":true});
        journal.key(job.run_id, "job.browser_seal", &asked).unwrap();
        let path = root.path().join("journal.json");
        let mut state: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let next = super::job(job.campaign_id);
        if goes_on {
            state["campaign"]["job"]["job_id"] = json!(next.job_id);
            state["campaign"]["job"]["run_id"] = json!(next.run_id);
        } else {
            state["campaign"]["job"] = Value::Null;
        }
        std::fs::write(&path, state.to_string()).unwrap();
        let (done, seen) = runs(journal.clone(), root.path(), move |asked| {
            match asked.path.rsplit('/').next().unwrap() {
                "reconcile" => settled(asked, json!({"status":7})),
                "status" => {
                    let mut status = queued_status(&next);
                    status["state"] = json!("succeeded");
                    status["terminal"] = json!(true);
                    Reply::Json(200, status)
                }
                "heartbeat" => online(),
                "updates" => versions(),
                "claim" => nothing_left(),
                other => panic!("{other}"),
            }
        })
        .await;
        done.unwrap();
        let claims = places(&seen, "/claim");
        assert_eq!(claims.len(), 1);
        assert_eq!(seen[claims[0]].body["campaign_id"], json!(job.campaign_id));
        let left = journal.state().unwrap();
        assert!(left.records.is_empty() && left.campaign.is_none());
    }
}

/// These say nothing about the kept work, so a new run would only lose it.
#[tokio::test]
async fn an_answer_that_is_not_about_the_kept_work_leaves_it_as_it_is() {
    for broken in ["updates", "reconcile", "heartbeat"] {
        let (root, journal, job) = kept(false);
        if broken == "reconcile" {
            let asked = json!({"fixture":true});
            journal.key(job.run_id, "job.heartbeat", &asked).unwrap();
        }
        let given = job.clone();
        let (done, seen) = runs(journal.clone(), root.path(), move |asked| {
            match asked.path.rsplit('/').next().unwrap() {
                what if what == broken => Reply::Json(200, json!({"make_way":7})),
                "status" => Reply::Json(200, queued_status(&given)),
                "heartbeat" => online(),
                "release" => Reply::Json(200, json!({"status":"queued"})),
                // The owner has to do something, so the run ends here.
                "claim" => Reply::Json(409, json!({"code":"claim_paused","message":"x"})),
                other => panic!("{other}"),
            }
        })
        .await;
        let error = done.unwrap_err();
        let claims = places(&seen, "/claim");
        if broken == "updates" {
            // The claim shows whether the two understand each other.
            assert_eq!(claims.len(), 1);
            let of = &seen[claims[0]].body["campaign_id"];
            assert_eq!(*of, json!(job.campaign_id));
        } else {
            assert_eq!(error.situation(), Situation::ServerUnread, "{broken}");
            assert!(claims.is_empty(), "{broken}");
        }
        let left = journal.state().unwrap().campaign.unwrap();
        assert_eq!(left.campaign_id, job.campaign_id, "{broken}");
        assert_eq!(left.job.unwrap().job_id, job.job_id, "{broken}");
    }
}

#[test]
fn only_an_unreadable_answer_about_the_kept_work_makes_a_run_begin_anew() {
    use crate::campaign::remedies::Remedy;
    for (operation, remedy) in [
        ("job.claim", Remedy::BeginAnew),
        ("job.status", Remedy::BeginAnew),
        ("post.seal", Remedy::BeginAnew),
        ("upload.initialize", Remedy::BeginAnew),
        ("agent.heartbeat", Remedy::Tell),
        ("pace.ask", Remedy::Tell),
        ("verify", Remedy::Tell),
    ] {
        let error = Error::new(Kind::Protocol)
            .no_answer()
            .at_operation(operation);
        assert_eq!(error.remedy(true), remedy, "{operation}");
    }
}
