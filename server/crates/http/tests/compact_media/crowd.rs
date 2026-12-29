//! Several computers collect several profiles at the same time. Each of them dies anywhere, goes
//! on with its own job, forgets it or takes over that of another, and speaks on when its run is
//! long over.
//! In the end every photo is on the NAS exactly once, and nothing is left that nobody ends.
use super::{
    random::{Random, noise},
    support::{Client, Harness, PRIVATE_HOST, Reply, lease, request},
};
use axum::{body::Body, http::StatusCode};
use futures_util::future::join_all;
use muselens_core::photos::media::AnalysisDecision::Human;
use muselens_media::{base::bytes::hash_bytes, worker::ArchiveWorker};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};
use uuid::Uuid;

const PROFILES: u32 = 3;
const POSTS: u32 = 4;
/// Some posts show a photo that another profile has, too.
const PHOTOS: u32 = 9;
const ASKS: usize = 14;

const OVER: [&str; 4] = ["expired_lease", "lease_lost", "stale_fence", "stale_lease"];

/// A computer went away, or its run was not its own any more.
struct Gone;
type Step<T> = Result<T, Gone>;

struct Crowd<'a> {
    h: &'a Harness,
    seed: u64,
    photos: Vec<Vec<u8>>,
}
impl Crowd<'_> {
    fn profile(&self, number: u32) -> String {
        format!("crowd_{}_{number}", self.seed)
    }
    fn codes(&self, profile: u32) -> Vec<String> {
        let codes = (0..POSTS).map(|post| format!("CROWD{}X{profile}X{post}", self.seed));
        codes.collect()
    }
    fn photo(&self, code: &str) -> &[u8] {
        let mut numbers = code.rsplit('X').map(|number| number.parse::<u32>());
        let (post, profile) = (numbers.next().unwrap(), numbers.next().unwrap());
        let number = (profile.unwrap() * POSTS + post.unwrap()) % PHOTOS;
        &self.photos[usize::try_from(number).unwrap()]
    }
}

/// One computer, with what it keeps when it starts again.
struct Computer<'a> {
    crowd: &'a Crowd<'a>,
    client: &'a Client,
    random: Random,
    campaigns: BTreeMap<u32, Uuid>,
    /// It never dies.
    calm: bool,
    told: Vec<String>,
}
impl Computer<'_> {
    fn lives(&mut self) -> Step<()> {
        if !self.calm && self.random.below(14) == 0 {
            return Err(Gone);
        }
        Ok(())
    }
    async fn say(&mut self, claim: &Value, path: &str, more: Value) -> Step<Value> {
        self.lives()?;
        let mut body = lease(claim);
        for (key, value) in more.as_object().unwrap() {
            body[key] = value.clone();
        }
        let key = (path != "worklist").then(Uuid::new_v4);
        let path = format!("/api/v1/jobs/{}/{path}", claim["job_id"].as_str().unwrap());
        let token = Some(self.client.token.as_str());
        let reply = self
            .crowd
            .h
            .api("POST", &path, token, key, Some(body))
            .await;
        self.answer(&path, &reply)
    }
    /// Only a run that is over is refused, and nothing ever breaks.
    fn answer(&mut self, path: &str, reply: &Reply) -> Step<Value> {
        if reply.status == StatusCode::OK {
            return Ok(reply.json());
        }
        let text = String::from_utf8_lossy(&reply.bytes).into_owned();
        let (seed, status) = (self.crowd.seed, reply.status);
        assert!(
            status == StatusCode::CONFLICT && !self.calm,
            "seed {seed}: {path} {status} {text}"
        );
        self.told
            .push(reply.json()["code"].as_str().unwrap().to_owned());
        Err(Gone)
    }

    /// Asks for the profile until it gets it, or `None` when there is nothing left to do.
    async fn claim(&mut self, profile: u32) -> Option<Value> {
        let mut refused = String::new();
        for _ in 0..if self.calm { 1_000 } else { 20 } {
            let campaign = *self.campaigns.entry(profile).or_insert_with(Uuid::new_v4);
            let body = json!({"campaign_id":campaign,"profile_username":self.crowd.profile(profile),
                "capabilities":self.client.capabilities});
            let token = Some(self.client.token.as_str());
            let key = Some(Uuid::new_v4());
            let reply = self
                .crowd
                .h
                .api("POST", "/api/v1/jobs/claim", token, key, Some(body))
                .await;
            match reply.status {
                StatusCode::OK => return Some(reply.json()),
                // That one ended, also when another computer took it over.
                StatusCode::NO_CONTENT => {
                    self.campaigns.remove(&profile);
                    return None;
                }
                StatusCode::CONFLICT => refused = reply.json().to_string(),
                status => panic!("{status} {}", reply.json()),
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let seed = self.crowd.seed;
        assert!(!self.calm, "seed {seed}: never handed out: {refused}");
        None
    }

    async fn collect(&mut self, claim: &Value, profile: u32) -> Step<()> {
        let codes = self.crowd.codes(profile);
        let posts: Vec<_> = codes
            .iter()
            .enumerate()
            .map(|(index, code)| {
                json!({"shortcode":code,"canonical_url":format!("https://www.instagram.com/p/{code}/"),
                    "position":index+1,"pin_state":"unpinned","membership_state":"verified"})
            })
            .collect();
        let scan = json!({"mode":"bootstrap","pass_number":1,"batch_sequence":1,"final_batch":true,
            "reached_end":true,"coverage_incomplete":false});
        self.say(claim, "discoveries", json!({"scan":scan,"posts":posts}))
            .await?;
        let work = self
            .say(claim, "worklist", json!({"post_skips":true}))
            .await?;
        for post in work["posts"].as_array().unwrap() {
            if post["acquisition_skipped"] != true {
                self.open(claim, post["shortcode"].as_str().unwrap())
                    .await?;
            }
        }
        self.say(claim, "complete", json!({})).await?;
        Ok(())
    }
    async fn open(&mut self, claim: &Value, code: &str) -> Step<()> {
        let post = format!("posts/{code}");
        let resumed = self
            .say(claim, &format!("{post}/resume"), json!({"post_skips":true}))
            .await?;
        if resumed["terminal_for_job"] == true {
            return Ok(());
        }
        let now = chrono::Utc::now().to_rfc3339();
        let seen = json!({"published_at_utc":"2026-10-01T00:00:00Z","observed_at":now});
        self.say(claim, &format!("{post}/inspect"), seen).await?;
        let photo = self.crowd.photo(code);
        let descriptor = Harness::descriptor(code, photo);
        let declared = json!({"contract_version":1,"descriptor":descriptor,
            "byte_identity":hash_bytes(photo).unwrap()});
        let mut receipt = self.say(claim, "assets/preflight", declared).await?;
        let id = receipt["receipt_id"].clone();
        for _ in 0..4_000 {
            match receipt["action"].as_str().unwrap() {
                "complete" => return Ok(()),
                "analyze" => {
                    let path = format!("assets/{}/analysis", receipt["asset_id"]);
                    let report = self.crowd.h.report(photo, Human);
                    let report = json!({"contract_version":1,"receipt_id":id,"report":report});
                    receipt = self.say(claim, &path, report).await?;
                }
                "upload" => {
                    let mut upload = descriptor;
                    upload["receipt_id"] = id;
                    upload["report_id"] = receipt["report_id"].clone();
                    return self.upload(claim, upload, photo).await;
                }
                _ => {
                    self.lives()?;
                    tokio::time::sleep(Duration::from_millis(3)).await;
                    receipt = self.receipt(claim, &id).await?;
                }
            }
        }
        panic!("seed {}: nobody looks for {code}", self.crowd.seed);
    }
    async fn receipt(&mut self, claim: &Value, id: &Value) -> Step<Value> {
        let job = claim["job_id"].as_str().unwrap();
        let path = format!("/api/v1/jobs/{job}/asset-receipts/{}", id.as_str().unwrap());
        let token = Some(self.client.token.as_str());
        let reply = self.crowd.h.api("GET", &path, token, None, None).await;
        self.answer(&path, &reply)
    }
    async fn upload(&mut self, claim: &Value, wanted: Value, photo: &[u8]) -> Step<()> {
        let upload = self.say(claim, "uploads/init", wanted).await?;
        if upload["disposition"] != "upload_required" {
            return Ok(());
        }
        self.lives()?;
        let text = |name: &str| claim[name].as_str().unwrap().to_owned();
        let headers = [
            ("authorization", format!("Bearer {}", self.client.token)),
            ("idempotency-key", Uuid::new_v4().to_string()),
            ("x-job-id", text("job_id")),
            ("x-run-id", text("run_id")),
            ("x-lease-token", text("lease_token")),
            ("x-fence-generation", claim["fence_generation"].to_string()),
            ("content-length", photo.len().to_string()),
            ("content-type", "image/png".into()),
            ("x-content-sha256", hash_bytes(photo).unwrap().sha256),
        ];
        let id = upload["upload_id"].as_str().unwrap();
        let path = format!("/api/v1/uploads/{id}/content");
        // The power goes in the middle of the bytes.
        let cut = !self.calm && self.random.below(8) == 0;
        let body = if cut {
            let half = bytes::Bytes::copy_from_slice(&photo[..photo.len() / 2]);
            let gone = Err(std::io::Error::other("synthetic power cut"));
            Body::from_stream(futures_util::stream::iter([Ok(half), gone]))
        } else {
            Body::from(photo.to_vec())
        };
        let reply = request(
            &self.crowd.h.api,
            "PUT",
            &path,
            PRIVATE_HOST,
            &headers,
            body,
        )
        .await;
        if cut {
            assert!(!reply.status.is_success());
            return Err(Gone);
        }
        self.answer(&path, &reply).map(drop)
    }

    /// Whether the job of this claim ended well. The server may need a moment for it.
    async fn ended(&mut self, claim: &Value) -> bool {
        for _ in 0..4_000 {
            let end = self.crowd.h.terminal(self.client, claim).await;
            if end["terminal"] == true {
                let seed = self.crowd.seed;
                assert_ne!(end["state"], "failed", "seed {seed}: {end}");
                return end["state"] == "succeeded";
            }
            if !self.calm {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        panic!("seed {}: the job never ends: {claim}", self.crowd.seed);
    }
    async fn day(mut self) -> Vec<String> {
        for _ in 0..ASKS {
            let profile = u32::try_from(self.random.below(3)).unwrap() % PROFILES;
            if self.random.below(6) == 0 {
                // What it had written down is lost.
                self.campaigns.clear();
            }
            let Some(claim) = self.claim(profile).await else {
                continue;
            };
            match self.collect(&claim, profile).await {
                Ok(()) => drop(self.ended(&claim).await),
                // The owner pauses it, or it is only gone.
                Err(Gone) if self.random.below(3) == 0 => {
                    let pause = json!({"reason":"fixture"});
                    let _ = self.say(&claim, "release", pause).await;
                }
                Err(Gone) => {}
            }
        }
        self.told
    }
}

/// The server saves, and the time passes, until all computers are done.
async fn server(h: &Harness, worker: &mut ArchiveWorker, mut random: Random, over: &AtomicBool) {
    while !over.load(Relaxed) {
        if !worker.process_one().await.expect("Worker step") {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        // Also in the middle of all work, whoever looks finds records that agree.
        if random.below(12) == 0 {
            h.keeps_its_promises("in the middle").await;
        }
        if random.below(6) == 0 {
            // Mostly of a computer that is gone, and at times of one that is only slow.
            sqlx::query(
                "UPDATE library.job_runs SET lease_expires_at=clock_timestamp() WHERE id IN (
                  SELECT id FROM library.job_runs WHERE state IN ('leased','running') ORDER BY random() LIMIT 1)",
            )
            .execute(&h.pool)
            .await
            .unwrap();
        }
    }
}

async fn computers_share_the_server(
    h: &Harness,
    clients: &[Client],
    worker: &mut ArchiveWorker,
    seed: u64,
) {
    let photos = (0..PHOTOS).map(|photo| noise(seed + 500, photo)).collect();
    let crowd = Crowd { h, seed, photos };
    for profile in 0..PROFILES {
        h.profile(&crowd.profile(profile), &format!("Crowd {seed} {profile}"))
            .await;
    }
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let mut next = || Random(u64::try_from(random.below(usize::MAX)).unwrap() | 1);
    let computer = |client, random, calm| Computer {
        crowd: &crowd,
        client,
        random,
        campaigns: BTreeMap::new(),
        calm,
        told: Vec::new(),
    };
    let over = AtomicBool::new(false);
    let time = next();
    let days: Vec<_> = clients
        .iter()
        .map(|client| computer(client, next(), false).day())
        .collect();
    let days = async {
        let told = join_all(days).await;
        over.store(true, Relaxed);
        told.concat()
    };
    let (told, ()) = tokio::join!(days, server(h, worker, time, &over));

    // Now nothing goes wrong any more, and one computer collects what is left.
    sqlx::query("UPDATE library.job_runs SET lease_expires_at=clock_timestamp() WHERE state IN ('leased','running')")
        .execute(&h.pool)
        .await
        .unwrap();
    h.drain(worker).await;
    over.store(false, Relaxed);
    let calm = async {
        let mut last = computer(&clients[0], next(), true);
        for profile in 0..PROFILES {
            let claim = last.claim(profile).await.expect("A new job");
            assert!(last.collect(&claim, profile).await.is_ok());
            assert!(last.ended(&claim).await);
        }
        over.store(true, Relaxed);
    };
    let calm_server = async {
        while !over.load(Relaxed) {
            if !worker.process_one().await.expect("Worker step") {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        }
    };
    tokio::join!(calm, calm_server);
    for code in (0..PROFILES).flat_map(|profile| crowd.codes(profile)) {
        assert_eq!(h.slide(&code).await.status, "saved", "seed {seed}: {code}");
        assert_eq!(h.copies(crowd.photo(&code)), 1, "seed {seed}: {code}");
    }
    let left: Vec<(String, String)> = sqlx::query_as(
        "SELECT kind,state FROM library.processing_tasks WHERE kind IN ('publish','verify')
          AND state NOT IN ('done','succeeded')
         UNION ALL SELECT 'job',state FROM library.jobs WHERE state NOT IN ('succeeded','cancelled')",
    )
    .fetch_all(&h.pool)
    .await
    .unwrap();
    assert_eq!(left, [], "seed {seed}: {told:?}");
    h.keeps_its_promises(&format!("seed {seed}")).await;
    // A run that is over is all that was ever refused.
    for refusal in told {
        assert!(OVER.contains(&&refusal[..]), "seed {seed}: {refusal}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn no_photo_is_lost_between_computers() {
    let h = Harness::new().await;
    let mut clients = vec![h.downloader().await];
    for name in ["Second", "Third"] {
        clients.push(h.enroll(name).await);
    }
    for client in &mut clients {
        client.capabilities["post_skip_contracts"] = json!([1, 2]);
    }
    let mut worker = h.worker();
    worker.start().await.unwrap();
    let seeds = std::env::var("MUSELENS_TEST_SEEDS").map_or(6, |seeds| seeds.parse().unwrap());
    for seed in 1..=seeds {
        computers_share_the_server(&h, &clients, &mut worker, seed).await;
    }
}
