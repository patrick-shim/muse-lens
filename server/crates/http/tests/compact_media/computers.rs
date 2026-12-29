//! Two computers and one profile: never both at the same time, and none waits for one that is
//! gone. Two profiles and one post: each of them has it, and its photo is there once.
use super::{
    arrivals::Started,
    ended::post,
    support::{Client, Harness, Reply, lease, png},
};
use axum::http::StatusCode;
use muselens_core::{
    base::canonical,
    photos::media::{AnalysisDecision::Human, HISTORICAL_MODEL_MANIFEST, HumanFilter},
    setup::configuration::ValidatedConfiguration,
};
use muselens_media::worker::ArchiveWorker;
use serde_json::{Value, json};
use uuid::Uuid;

const PROFILE: &str = "left_fixture";

async fn ask(h: &Harness, client: &Client, profile: Option<&str>, explains: bool) -> Reply {
    let mut capabilities = client.capabilities.clone();
    if explains {
        capabilities["claim_conflict_reasons"] = json!(true);
        capabilities["claim_readiness_contracts"] = json!([1]);
    }
    let body = json!({"campaign_id":Uuid::new_v4(),"profile_username":profile,"capabilities":capabilities});
    let token = Some(client.token.as_str());
    h.api(
        "POST",
        "/api/v1/jobs/claim",
        token,
        Some(Uuid::new_v4()),
        Some(body),
    )
    .await
}
async fn again(h: &Harness, client: &Client, claim: &Value) -> Reply {
    let body = json!({"campaign_id":claim["campaign_id"],"profile_username":PROFILE,"capabilities":client.capabilities});
    let token = Some(client.token.as_str());
    h.api(
        "POST",
        "/api/v1/jobs/claim",
        token,
        Some(Uuid::new_v4()),
        Some(body),
    )
    .await
}
async fn power_goes(h: &Harness, slide: &Started) {
    sqlx::query("UPDATE library.job_runs SET lease_expires_at=clock_timestamp()-interval '1 second' WHERE id=$1::text::uuid")
        .bind(slide.claim["run_id"].as_str().unwrap())
        .execute(&h.pool)
        .await
        .unwrap();
}
async fn state(h: &Harness, claim: &Value) -> String {
    sqlx::query_scalar("SELECT state FROM library.jobs WHERE id=$1::text::uuid")
        .bind(claim["job_id"].as_str().unwrap())
        .fetch_one(&h.pool)
        .await
        .unwrap()
}
/// The app stops and lets go of the job.
async fn put_aside(h: &Harness, client: &Client, claim: &Value) {
    let mut body = lease(claim);
    body["reason"] = json!("fixture");
    let path = format!("/api/v1/jobs/{}/release", claim["job_id"].as_str().unwrap());
    let token = Some(client.token.as_str());
    h.api("POST", &path, token, Some(Uuid::new_v4()), Some(body))
        .await
        .expect(StatusCode::OK);
}
/// A run of all profiles that is put aside at once.
async fn all_profiles(h: &Harness, client: &Client) {
    let reply = ask(h, client, None, true).await;
    reply.expect(StatusCode::OK);
    let claim = reply.json();
    put_aside(h, client, &claim).await;
    sqlx::query("UPDATE library.jobs SET state='cancelled',finished_at=clock_timestamp() WHERE campaign_id=$1::text::uuid AND state='queued'")
        .bind(claim["campaign_id"].as_str().unwrap())
        .execute(&h.pool)
        .await
        .unwrap();
}

/// The server ends the last job of a profile while another computer asks for that profile. One has
/// the job and wants the profile, the other the profile and then the job.
pub async fn a_job_ends_while_it_is_asked_for(h: &Harness, client: &Client, other: &Client) {
    const ENDING: &str = "ending_fixture";
    h.profile(ENDING, "Ending").await;
    let reply = ask(h, client, Some(ENDING), true).await;
    reply.expect(StatusCode::OK);
    let claim = reply.json();
    put_aside(h, client, &claim).await;
    let mut ends = h.pool.begin().await.unwrap();
    sqlx::query("SELECT FROM library.jobs WHERE id=$1::text::uuid FOR UPDATE")
        .bind(claim["job_id"].as_str().unwrap())
        .execute(&mut *ends)
        .await
        .unwrap();
    let noted = async {
        while !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT FROM pg_locks WHERE NOT granted)",
        )
        .fetch_one(&h.pool)
        .await
        .unwrap()
        {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        sqlx::query("UPDATE library.profiles SET scan_finished=true WHERE username=$1")
            .bind(ENDING)
            .execute(&mut *ends)
            .await
            .unwrap();
        ends.commit().await.unwrap();
    };
    let (reply, ()) = tokio::join!(ask(h, other, Some(ENDING), true), noted);
    reply.expect(StatusCode::OK);
    put_aside(h, other, &reply.json()).await;
}

pub async fn another_computer_goes_on(
    h: &Harness,
    client: &Client,
    other: &Client,
    worker: &mut ArchiveWorker,
) {
    h.profile(PROFILE, "Left").await;
    let photo = png([12, 0, 0, 255]);
    let first = h.start(client, PROFILE, "LEFT1", &photo, Human).await;
    for explains in [false, true] {
        let reply = ask(h, other, Some(PROFILE), explains).await;
        reply.expect(StatusCode::CONFLICT);
        assert_eq!(reply.json()["code"], "browser_busy");
    }
    // The data of the app was copied to another computer: the same key, and the same run or a new one.
    for reply in [
        again(h, client, &first.claim).await,
        ask(h, client, Some(PROFILE), true).await,
        ask(h, client, None, true).await,
    ] {
        reply.expect(StatusCode::CONFLICT);
        let code = reply.json()["code"].clone();
        assert!(
            code == "browser_busy" || code == "profile_already_queued",
            "{code}"
        );
    }
    assert_eq!(state(h, &first.claim).await, "leased");

    // The photo was announced and never came. The owner asks the other computer for the profile.
    power_goes(h, &first).await;
    // First the server ends what it looks for already.
    let reply = ask(h, other, Some(PROFILE), true).await;
    reply.expect(StatusCode::CONFLICT);
    assert_eq!(reply.json()["code"], "claim_processing");
    h.drain(worker).await;
    let second = h.start(other, PROFILE, "LEFT1", &photo, Human).await;
    assert_eq!(state(h, &first.claim).await, "cancelled");
    let lost = h.terminal(client, &first.claim).await;
    assert_eq!(
        (&lost["state"], &lost["terminal"]),
        (&json!("cancelled"), &json!(true))
    );
    h.drain(worker).await;
    h.send(other, &second).await;
    h.drain(worker).await;
    h.end(other, worker, &second).await;
    assert_eq!(h.slide("LEFT1").await.status, "saved");
    assert_eq!(h.copies(&photo), 1);

    // The computer that is back cannot go on with what was taken over.
    let reply = again(h, client, &first.claim).await;
    assert!(reply.status == StatusCode::NO_CONTENT, "{}", reply.status);

    // Nobody chose this profile, and its computer was here a moment ago.
    let third = h
        .start(client, PROFILE, "LEFT2", &png([12, 1, 0, 255]), Human)
        .await;
    power_goes(h, &third).await;
    h.drain(worker).await;
    all_profiles(h, other).await;
    assert_eq!(state(h, &third.claim).await, "queued");
    sqlx::query(
        "UPDATE library.clients SET last_seen_at=clock_timestamp()-interval '25 hours' WHERE id=$1",
    )
    .bind(client.id)
    .execute(&h.pool)
    .await
    .unwrap();
    all_profiles(h, other).await;
    assert_eq!(state(h, &third.claim).await, "cancelled");
}

/// The detector and the settings of October. The run began with them, and the server refuses to
/// change them as long as a photo is awaited that only the next run could bring.
async fn of_october(h: &Harness, claim: &Value) {
    let mut document = h.config.as_value().clone();
    let object = document.as_object_mut().unwrap();
    object.remove("person_filter");
    object.insert("config_version".into(), json!(3));
    object.insert("human_filter".into(), json!(HumanFilter::default()));
    let old = ValidatedConfiguration::new(document).unwrap();
    let digest = canonical::sha256(old.as_value()).unwrap();
    sqlx::query(
        "WITH settings AS (
             INSERT INTO library.settings SELECT (jsonb_populate_record(s, jsonb_build_object('id',(SELECT max(id)+1 FROM library.settings),
                 'document',$2::jsonb,'sha256',$3::text,'active',false))).* FROM library.settings s
             WHERE s.category='policy' AND s.name='download' AND s.active
             ON CONFLICT DO NOTHING RETURNING id),
         used AS (SELECT id FROM settings UNION SELECT id FROM library.settings WHERE document=$2::jsonb LIMIT 1),
         run AS (UPDATE library.job_runs SET resolved_config=$2::jsonb,resolved_config_sha256=$3 WHERE id=$4::text::uuid)
         UPDATE library.jobs SET config_revision_id=used.id,config_overrides_snapshot='{}' FROM used WHERE jobs.id=$1::text::uuid",
    )
    .bind(claim["job_id"].as_str().unwrap())
    .bind(old.as_value())
    .bind(digest)
    .bind(claim["run_id"].as_str().unwrap())
    .execute(&h.pool)
    .await
    .unwrap();
}

/// A run was cut off in October, after it announced a photo or began to send it. The app asks for
/// its profile with a new run, and nothing is asked of anybody.
pub async fn a_run_of_october_goes_on(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    for (color, begun) in [(1, false), (2, true)] {
        let (profile, saved, awaited) = (
            format!("october_{color}"),
            format!("OCTSAVED{color}"),
            format!("OCTAWAITED{color}"),
        );
        let codes = [saved.as_str(), awaited.as_str()];
        h.profile(&profile, &profile).await;
        let claim = h.claim_profile(client, &profile).await;
        h.discover(client, &claim, &codes).await;
        let mut photos = Vec::new();
        for (index, code) in codes.into_iter().enumerate() {
            let payload = png([14, color, u8::try_from(index).unwrap(), 255]);
            h.inspect(client, &claim, code).await;
            let (receipt, descriptor, report) =
                h.analyze(client, &claim, code, &payload, Human).await;
            photos.push(Started {
                claim: claim.clone(),
                receipt,
                descriptor,
                report: report.report_id,
                payload,
            });
        }
        h.drain(worker).await;
        h.send(client, &photos[0]).await;
        h.drain(worker).await;
        if begun {
            h.announce(client, &photos[1], Uuid::new_v4()).await;
        }
        assert_eq!(h.slide(&saved).await.status, "saved");
        of_october(h, &claim).await;
        power_goes(h, &photos[1]).await;

        let policy = h.config.analysis_policy().unwrap();
        let mut capabilities = client.capabilities.clone();
        capabilities["browser"] = json!("webkit");
        let upgrade = json!({"campaign_id":claim["campaign_id"],"previous_run_id":claim["run_id"],
            "previous_model_manifest_sha256":HISTORICAL_MODEL_MANIFEST,
            "model_manifest_sha256":policy.model_manifest_sha256,"capabilities":capabilities});
        let path = format!(
            "/api/v1/jobs/{}/processing-upgrade",
            claim["job_id"].as_str().unwrap()
        );
        let refused = h
            .api(
                "POST",
                &path,
                Some(&client.token),
                Some(Uuid::new_v4()),
                Some(upgrade),
            )
            .await;
        refused.expect(StatusCode::CONFLICT);
        assert_eq!(
            refused.json()["message"],
            "Upgrade requires all prior receipts, uploads and worker tasks to settle."
        );

        let mut tries = 0;
        let next = loop {
            let reply = ask(h, client, Some(&profile), true).await;
            if reply.status == StatusCode::OK {
                break reply.json();
            }
            // Only waits that pass by themselves.
            assert_eq!(reply.json()["code"], "claim_processing");
            tries += 1;
            assert!(tries < 5);
            h.drain(worker).await;
        };
        assert_ne!(next["job_id"], claim["job_id"]);
        assert_eq!(state(h, &claim).await, "cancelled");
        h.discover(client, &next, &codes).await;
        // What came in October is there, so the app fetches no photo of that post.
        h.inspect(client, &next, &saved).await;
        let kept = h.resume(client, &next, &saved).await;
        assert_eq!(kept["slides"][0]["state"], "retained", "{kept}");
        let slides =
            json!({"slides":[{"slide_index":1,"stable_key":format!("{saved}:1"),"kind":"photo"}]});
        post(h, client, &next, &format!("posts/{saved}/seal"), slides).await;
        h.inspect(client, &next, &awaited).await;
        let (receipt, descriptor, report) = h
            .analyze(client, &next, &awaited, &photos[1].payload, Human)
            .await;
        let again = Started {
            claim: next,
            receipt,
            descriptor,
            report: report.report_id,
            payload: photos[1].payload.clone(),
        };
        h.drain(worker).await;
        h.send(client, &again).await;
        h.drain(worker).await;
        h.end(client, worker, &again).await;
        for photo in &photos {
            assert_eq!(h.copies(&photo.payload), 1);
        }
        assert_eq!(h.slide(&awaited).await.status, "saved");
    }
}

/// Instagram shows a post that two accounts made together in the lists of both.
pub async fn a_post_of_two_profiles(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    const CODE: &str = "TOGETHER";
    let photo = png([13, 0, 0, 255]);
    for (profile, folder) in [("author_fixture", "Author"), ("guest_fixture", "Guest")] {
        h.profile(profile, folder).await;
        let slide = h.start(client, profile, CODE, &photo, Human).await;
        h.drain(worker).await;
        h.send(client, &slide).await;
        h.drain(worker).await;
        h.end(client, worker, &slide).await;
    }
    let records: Vec<(String, String, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT r.username,s.status,s.file_id,s.location_id FROM library.post_photos s
         JOIN library.posts o ON o.id=s.post_id JOIN library.profiles r ON r.id=o.profile_id
         WHERE o.shortcode=$1 ORDER BY 1",
    )
    .bind(CODE)
    .fetch_all(&h.pool)
    .await
    .unwrap();
    let [one, two] = &records[..] else {
        panic!("{records:?}")
    };
    assert_eq!((&one.1[..], &two.1[..]), ("saved", "saved"));
    assert!(one.2.is_some() && one.3.is_some());
    assert_eq!((one.2, one.3), (two.2, two.3));
    assert_eq!(h.copies(&photo), 1);
}
