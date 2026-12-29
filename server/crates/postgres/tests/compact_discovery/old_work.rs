//! Work that earlier versions left behind, in every shape that the database of the owner has
//! ever held. Its rows are written here as they stood then, and not by the code of today, so
//! that a change of today cannot make them fit. Every wish of the owner has to work with each.
//!
//! When `today_leaves_no_new_shape` fails, this version stores something in a new way. Add the
//! new shape and keep the old ones: they are in the database.
use super::*;
use muselens_core::base::canonical;

/// The settings with which jobs were made. A file here never changes.
const SETTINGS: [(u64, &str); 3] = [
    (3, include_str!("old_work/settings-3.json")),
    (4, include_str!("old_work/settings-4.json")),
    (5, include_str!("old_work/settings-5.json")),
];
const NEVER_STARTED: &str = "never started";

struct Shape {
    name: String,
    settings: u64,
    /// What differs from a job that waits after its only run was given back.
    changes: Vec<String>,
    /// The wishes that have to wait, and why. All others work at once.
    refused: Vec<(Wish, &'static str)>,
}
struct Old {
    settings: u64,
    campaign: Uuid,
    selector: Option<String>,
    job: Uuid,
    profile: String,
    other: String,
}

/// What the owner may want while there is old work.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wish {
    /// The app still has its files and goes on.
    GoOn,
    /// End it on the page of the server.
    Stop,
    /// Collect another profile.
    Another,
    /// Collect the profile from an app that has no files of the old work.
    Anew,
    /// Collect all profiles, and this one has to be among them.
    All,
}
use Wish::*;

fn document(version: u64) -> Value {
    let text = SETTINGS.iter().find(|(number, _)| *number == version);
    serde_json::from_str(text.unwrap().1).unwrap()
}

struct Museum<'a> {
    world: &'a World,
    /// Its profiles begin with it.
    name: &'static str,
    /// The settings with which the owner makes new jobs.
    revisions: HashMap<u64, i64>,
    count: std::cell::Cell<usize>,
}
impl<'a> Museum<'a> {
    async fn open(world: &'a World, name: &'static str) -> Self {
        let mut revisions = HashMap::new();
        for (version, _) in SETTINGS {
            let document = document(version);
            let id = sqlx::query_scalar("INSERT INTO library.settings(category,name,revision_no,schema_version,document,document_sha256,created_by,created_at)
                SELECT 'policy','download',max(revision_no)+1,$1,$2,$3,'old',clock_timestamp()-interval '60 days' FROM library.settings WHERE category='policy' AND name='download'
                ON CONFLICT(document_sha256) WHERE category='policy' AND name='download' DO UPDATE SET note=NULL RETURNING id")
                .bind(version as i32).bind(&document).bind(canonical::sha256(&document).unwrap()).fetch_one(&world.pool).await.unwrap();
            revisions.insert(version, id);
        }
        Self {
            world,
            name,
            revisions,
            count: 0.into(),
        }
    }
    /// Nothing but the next shape is open.
    async fn clear(&self) {
        for sql in [
            "UPDATE library.job_runs SET state='interrupted',finished_at=clock_timestamp() WHERE state IN ('leased','running')",
            "UPDATE library.jobs SET state='cancelled',finished_at=clock_timestamp() WHERE state NOT IN ('succeeded','failed','cancelled')",
            "UPDATE library.receipts SET state='deferred_error' WHERE descriptor_sha256=repeat('a',64) AND state<>'filtered'",
            "UPDATE library.profiles SET enabled=false",
        ] {
            sqlx::query(sql).execute(&self.world.pool).await.unwrap();
        }
    }
    fn next_name(&self) -> String {
        self.count.set(self.count.get() + 1);
        format!("{}_{}", self.name, self.count.get())
    }
    async fn put(&self, shape: &Shape) -> Old {
        let pool = &self.world.pool;
        self.clear().await;
        let profile = self.next_name();
        let other = format!("{profile}_other");
        self.world.profile(&other).await;
        self.world.profile(&profile).await;
        let id: i64 = sqlx::query_scalar("SELECT id FROM library.profiles WHERE username=$1")
            .bind(&profile)
            .fetch_one(pool)
            .await
            .unwrap();
        let (campaign, job, run) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let revision = self.revisions[&shape.settings];
        let document = document(shape.settings);
        let archive: (String, Uuid) = sqlx::query_as("SELECT location_key,archive_uuid FROM library.storage_roots WHERE enabled AND verification_status='healthy'")
            .fetch_one(pool).await.unwrap();
        sqlx::query("INSERT INTO library.campaigns(id,agent_id,profile_username,config_revision_id,storage_location_key,state,profile_count,created_at)
            VALUES($1,$2,$3,$4,$5,'open',1,clock_timestamp()-interval '58 days')")
            .bind(campaign).bind(self.world.agent.id).bind(&profile).bind(revision).bind(&archive.0).execute(pool).await.unwrap();
        // The app before 0.00.10 left a job that never started without a time and without an error.
        let started = !shape.name.starts_with(NEVER_STARTED);
        sqlx::query("INSERT INTO library.jobs(id,campaign_id,campaign_position,profile_id,job_type,config_revision_id,storage_location_key,profile_snapshot,config_overrides_snapshot,execution_contract,state,priority,not_before,requested_by,cancel_requested,created_at,started_at)
            VALUES($1,$2,1,$3,'sync',$4,$5,$6,'{}','client_analysis_v1','queued',50,clock_timestamp()-interval '58 days','campaign',false,clock_timestamp()-interval '58 days',CASE WHEN $7 THEN clock_timestamp()-interval '58 days' END)")
            .bind(job).bind(campaign).bind(id).bind(revision).bind(&archive.0)
            .bind(json!({"id":id,"username":profile,"folder":profile})).bind(started).execute(pool).await.unwrap();
        // The server may not delete a run, so there is none from the start.
        let browser = if shape.settings == 3 {
            "webkit"
        } else {
            "chrome"
        };
        sqlx::query("INSERT INTO library.job_runs(id,job_id,attempt_number,agent_id,browser_name,resolved_config,resolved_config_sha256,storage_snapshot,state,fence_generation,lease_token_sha256,lease_expires_at,progress,started_at,last_heartbeat_at,finished_at,browser_slot)
            SELECT $1,$2,1,$3,$7,$4,$5,$6,'released',1,sha256('x'),clock_timestamp()-interval '58 days','{\"phase\":\"photo\",\"slide\":1}',clock_timestamp()-interval '58 days',clock_timestamp()-interval '58 days',clock_timestamp()-interval '58 days',1 WHERE $8")
            .bind(run).bind(job).bind(self.world.agent.id).bind(&document).bind(canonical::sha256(&document).unwrap())
            .bind(json!({"location_key":archive.0,"archive_uuid":archive.1})).bind(browser).bind(started).execute(pool).await.unwrap();
        let post: i64 = sqlx::query_scalar("INSERT INTO library.posts(profile_id,shortcode,canonical_url,discovery_order,source,status,carousel_complete,force_rescan,attempts,discovered_at,last_seen_at,updated_at)
            VALUES($1,$2,'https://www.instagram.com/p/x/',1,'grid','discovered',false,false,1,'2026-10-31T00:00:00Z','2026-10-31T00:00:00Z','2026-10-31T00:00:00Z') RETURNING id")
            .bind(id).bind(format!("Post{profile}")).fetch_one(pool).await.unwrap();
        let photo: i64 = sqlx::query_scalar("INSERT INTO library.post_photos(post_id,slide_index,stable_key,kind,status,force_reprocess,attempts,discovered_at,updated_at)
            VALUES($1,1,'one','photo','pending',false,1,'x','x') RETURNING id")
            .bind(post).fetch_one(pool).await.unwrap();
        for change in &shape.changes {
            let mut change = change.clone();
            for (word, value) in [
                (":job", format!("'{job}'::uuid")),
                (":run", format!("'{run}'::uuid")),
                (":campaign", format!("'{campaign}'::uuid")),
                (":computer", format!("'{}'::uuid", self.world.agent.id)),
                (":settings3", self.revisions[&3].to_string()),
                (":settings4", self.revisions[&4].to_string()),
                (":other", format!("'{other}'")),
                (":profile", id.to_string()),
                (":photo", photo.to_string()),
            ] {
                change = change.replace(word, &value);
            }
            sqlx::raw_sql(&change)
                .execute(pool)
                .await
                .unwrap_or_else(|error| panic!("{}: {change}: {error}", shape.name));
        }
        // The hash of a run is over its settings with those of the profile.
        if let Some(config) = sqlx::query_scalar::<_, Value>(
            "SELECT resolved_config FROM library.job_runs WHERE id=$1",
        )
        .bind(run)
        .fetch_optional(pool)
        .await
        .unwrap()
        {
            sqlx::query("UPDATE library.job_runs SET resolved_config_sha256=$2 WHERE id=$1")
                .bind(run)
                .bind(canonical::sha256(&config).unwrap())
                .execute(pool)
                .await
                .unwrap();
        }
        let selector =
            sqlx::query_scalar("SELECT profile_username FROM library.campaigns WHERE id=$1");
        Old {
            settings: shape.settings,
            campaign,
            selector: selector.bind(campaign).fetch_one(pool).await.unwrap(),
            job,
            profile,
            other,
        }
    }
    async fn claim(
        &self,
        campaign: Uuid,
        profile: Option<&str>,
        kept: Option<&[Uuid]>,
    ) -> Result<ClaimResponse, String> {
        let mut capable = capabilities(&self.world.config, true);
        for addition in [
            "resume_discovery_contracts",
            "open_list_contracts",
            "ownership_skip_contracts",
            "claim_readiness_contracts",
        ] {
            capable[addition] = json!([1]);
        }
        capable["claim_conflict_reasons"] = json!(true);
        if let Some(kept) = kept {
            capable["kept_campaigns"] = json!(kept);
        }
        let request = ClaimRequest::decode(json!({"campaign_id":campaign,"profile_username":profile,"browser_preference":"chrome","human_analysis_enabled":true,"capabilities":capable})).unwrap();
        let (jobs, agent) = (&self.world.jobs, &self.world.agent);
        match jobs.claim_job(agent, &request, Uuid::new_v4()).await {
            Ok(ClaimOutcome::Fresh(claim)) => Ok(*claim),
            Ok(_) => Err("there is nothing to do".into()),
            Err(error) => Err(told(error)),
        }
    }
    async fn grant(&self, old: &Old, wish: Wish) -> Result<(), String> {
        let of = |claim: ClaimResponse, name: &str| match claim.profile.username == name {
            true => Ok(()),
            false => Err(format!("it got {}", claim.profile.username)),
        };
        match wish {
            // The app starts anew by itself when the person check was an earlier one.
            GoOn if old.settings == 3 => match &old.selector {
                Some(_) => Box::pin(self.grant(old, Anew)).await,
                None => Box::pin(self.grant(old, All)).await,
            },
            GoOn => {
                let claim = self
                    .claim(old.campaign, old.selector.as_deref(), None)
                    .await?;
                assert_eq!(claim.job_id, old.job);
                Ok(())
            }
            Stop => {
                let admin = JobAdministrationRepository::new(self.world.pool.clone());
                let jobs = admin.preview_queue_cancel(&[old.job]).await.map_err(told)?;
                let targets: Vec<_> = jobs.iter().map(|job| job.target).collect();
                let ended = admin.cancel_queue_jobs(&targets, "fixture").await;
                ended.map(drop).map_err(told)
            }
            Another => of(
                self.claim(Uuid::new_v4(), Some(&old.other), None).await?,
                &old.other,
            ),
            Anew => of(
                self.claim(Uuid::new_v4(), Some(&old.profile), None).await?,
                &old.profile,
            ),
            All => {
                let campaign = Uuid::new_v4();
                self.claim(campaign, None, Some(&[])).await?;
                let there: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM library.jobs JOIN library.profiles ON profiles.id=profile_id WHERE campaign_id=$1 AND username=$2)")
                    .bind(campaign).bind(&old.profile).fetch_one(&self.world.pool).await.unwrap();
                there.then_some(()).ok_or("it was left out".into())
            }
        }
    }
}
fn told(error: muselens_core::Error) -> String {
    format!("{}: {}", error.code, error.message)
}

/// A photo of the old run in the given state.
fn photo(state: &str) -> String {
    let done = ["filtered"].contains(&state);
    format!(
        "INSERT INTO library.receipts(kind,agent_id,created_at,job_id,asset_id,created_run_id,last_run_id,descriptor,descriptor_sha256,byte_size,sha256,sha512,blake3,state,updated_at,report_id,terminal_at)
         SELECT 'asset',:computer,at,:job,:photo,:run,:run,'{{}}',repeat('a',64),9,repeat('a',64),repeat('a',128),repeat('a',64),'{state}',at,
             CASE WHEN {done} THEN gen_random_uuid() END,CASE WHEN {done} THEN at END FROM (SELECT clock_timestamp()-interval '58 days' AS at)"
    )
}
/// Settings that the profile had of its own when its job was made.
fn own_settings(settings: &str) -> [String; 2] {
    [
        format!("UPDATE library.jobs SET config_overrides_snapshot='{{{settings}}}' WHERE id=:job"),
        format!(
            "UPDATE library.job_runs SET resolved_config=resolved_config||(SELECT jsonb_object_agg(key,resolved_config->key||value) FROM jsonb_each('{{{settings}}}')) WHERE id=:run"
        ),
    ]
}
const SAVING: &str = "claim_processing: ";
const CHANGED: &str = "conflict: Selected queue jobs changed or have unsettled work";

fn shapes() -> Vec<Shape> {
    let mut all = Vec::new();
    let mut add =
        |name: &str, settings: &[u64], changes: &[&str], refused: &[(Wish, &'static str)]| {
            for settings in settings {
                all.push(Shape {
                    name: format!("{name}, settings {settings}"),
                    settings: *settings,
                    changes: changes.iter().map(|change| change.to_string()).collect(),
                    refused: refused.to_vec(),
                });
            }
        };
    let every = &[3, 4, 5];
    add("given back", every, &[], &[]);
    add(NEVER_STARTED, every, &[], &[]);
    for (state, error) in [
        ("failed", "Grid"),
        ("failed", "Service"),
        ("failed", "RateLimited"),
        ("interrupted", "LeaseExpired"),
    ] {
        add(
            &format!("its run {state} with {error}"),
            every,
            &[
                &format!(
                    "UPDATE library.job_runs SET state='{state}',error_type='{error}',error_message='x' WHERE id=:run"
                ),
                &format!(
                    "UPDATE library.jobs SET last_error_type='{error}',last_error_message='x' WHERE id=:job"
                ),
            ],
            &[],
        );
    }
    for (version, settings) in [
        (3, r#""human_filter":{"uncertain_policy":"keep"}"#),
        (4, r#""run":{"post_limit":500}"#),
        (
            4,
            r#""browsing":{"rhythm":"varied","speed":1.5,"post_delay_seconds":4}"#,
        ),
    ] {
        let [job, run] = own_settings(settings);
        add(
            &format!("own settings {settings}"),
            &[version],
            &[&job, &run],
            &[],
        );
    }
    // It never had bytes that the server works on, so nothing waits for it.
    for state in ["awaiting_analysis", "awaiting_upload", "publishing"] {
        add(
            &format!("a photo cut off while {state}"),
            every,
            &[&photo(state)],
            &[],
        );
    }
    for state in ["deferred_error", "quarantined"] {
        add(
            &format!("a photo that is {state}"),
            every,
            &[&photo(state)],
            &[],
        );
    }
    add(
        "a photo without a person",
        every,
        &[&photo("filtered")],
        &[],
    );
    // The server is reading what it has in the archive. That ends by itself.
    add(
        "a photo that is verifying_existing",
        every,
        &[&photo("verifying_existing")],
        &[(Stop, CHANGED), (Anew, SAVING), (All, "it was left out")],
    );
    add(
        "processing",
        every,
        &["UPDATE library.jobs SET state='processing' WHERE id=:job"],
        &[
            (GoOn, SAVING),
            (Stop, CHANGED),
            (Anew, SAVING),
            (All, "it was left out"),
        ],
    );
    // No version ever paused a job or asked one to end that waits, but the database allows it.
    add(
        "paused",
        every,
        &["UPDATE library.jobs SET state='paused' WHERE id=:job"],
        &[(GoOn, "claim_paused: ")],
    );
    add(
        "asked to end",
        every,
        &["UPDATE library.jobs SET cancel_requested=true WHERE id=:job"],
        &[(GoOn, "campaign_waiting: "), (Stop, CHANGED)],
    );
    let of_all =
        "UPDATE library.campaigns SET profile_username=NULL,profile_count=2 WHERE id=:campaign";
    add("the only one left of a run of all", every, &[of_all], &[]);
    for (state, version) in [("queued", 3), ("queued", 4), ("processing", 4)] {
        let refused: &[(Wish, &str)] = match state {
            "processing" => &[(Another, SAVING)],
            _ => &[],
        };
        add(&format!("one of a run of all with another one {state} with settings {version}"), every, &[of_all,
            &format!("INSERT INTO library.jobs SELECT (jsonb_populate_record(jobs,jsonb_build_object('id',gen_random_uuid(),'campaign_position',2,'state','{state}','started_at',NULL,
                'profile_id',(SELECT id FROM library.profiles WHERE username=:other),'config_revision_id',:settings{version},'config_overrides_snapshot','{{}}'::jsonb))).* FROM library.jobs WHERE id=:job"),
        ], refused);
    }
    all
}

/// Every wish with every shape. What is refused has a reason above, and nothing else is.
pub(super) async fn old_work_stands_in_nobodys_way(world: &World) {
    let museum = Museum::open(world, "old_wish").await;
    let mut wrong = Vec::new();
    for shape in shapes() {
        for wish in [GoOn, Stop, Another, Anew, All] {
            let old = museum.put(&shape).await;
            // The oldest settings are not gone on with: the app begins anew by itself.
            let meant = if wish == GoOn && shape.settings == 3 {
                Anew
            } else {
                wish
            };
            let known: Vec<_> = shape
                .refused
                .iter()
                .filter(|(refused, _)| *refused == meant)
                .collect();
            let fits = match museum.grant(&old, wish).await {
                Ok(()) if known.is_empty() => continue,
                Ok(()) => "it works, so this is no longer refused".into(),
                Err(why) if known.iter().any(|(_, known)| why.starts_with(known)) => continue,
                Err(why) => why,
            };
            wrong.push(format!("{} | {wish:?} | {fits}", shape.name));
        }
    }
    museum.clear().await;
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A run of all by an app that does not say what it kept leaves alone what this computer began.
/// Work that never started it takes in any case.
pub(super) async fn a_run_of_all_leaves_out_nobody(world: &World) {
    let museum = Museum::open(world, "old_all").await;
    let shapes = shapes();
    let shape = |name: &str| shapes.iter().find(|shape| shape.name == name).unwrap();
    for (name, says, taken) in [
        ("given back, settings 4", None, false),
        ("given back, settings 4", Some(true), false),
        ("given back, settings 4", Some(false), true),
        ("never started, settings 4", None, true),
        ("never started, settings 4", Some(true), true),
    ] {
        let old = museum.put(shape(name)).await;
        let kept = says.map(|says| Vec::from_iter(says.then_some(old.campaign)));
        let campaign = Uuid::new_v4();
        museum.claim(campaign, None, kept.as_deref()).await.unwrap();
        let listed: Vec<String> = sqlx::query_scalar("SELECT username FROM library.jobs JOIN library.profiles ON profiles.id=profile_id WHERE campaign_id=$1 ORDER BY username")
            .bind(campaign).fetch_all(&world.pool).await.unwrap();
        let mut expected = vec![old.other.clone()];
        if taken {
            expected.insert(0, old.profile.clone());
        }
        assert_eq!(listed, expected, "{name} {says:?}");
        let state: String = sqlx::query_scalar("SELECT state FROM library.jobs WHERE id=$1")
            .bind(old.job)
            .fetch_one(&world.pool)
            .await
            .unwrap();
        assert_eq!(state, if taken { "cancelled" } else { "queued" });
    }
    museum.clear().await;
}

/// A list that an old run read in part or whole. The next run goes on to the end, with new posts
/// on top, and opens every post that was not finished.
pub(super) async fn an_old_list_is_finished(world: &World) {
    let museum = Museum::open(world, "old_list").await;
    for (version, _) in SETTINGS {
        for until in [
            Until::Loading,
            Until::Worked(0),
            Until::Worked(4),
            Until::Closed,
        ] {
            for again in [true, false] {
                if again && version == 3 {
                    continue;
                }
                museum.clear().await;
                let name = museum.next_name();
                let mut profile = world.profile(&name).await;
                profile.continues = true;
                let mut feed = posts(&format!("{name}x").replace('_', ""), 30);
                profile.skips.insert(feed[2].code.clone());
                let campaign = Uuid::new_v4();
                let run = profile.run_on(campaign, 12, until, || feed.clone()).await;
                let job = run.claim.job_id;
                let old = document(version);
                sqlx::query("UPDATE library.jobs SET config_revision_id=$2,created_at=created_at-interval '58 days',started_at=started_at-interval '58 days' WHERE id=$1")
                    .bind(job).bind(museum.revisions[&version]).execute(&world.pool).await.unwrap();
                sqlx::query("UPDATE library.job_runs SET resolved_config=$2,resolved_config_sha256=$3,browser_name=CASE WHEN $4 THEN 'webkit' ELSE browser_name END WHERE job_id=$1")
                    .bind(job).bind(&old).bind(canonical::sha256(&old).unwrap()).bind(version == 3).execute(&world.pool).await.unwrap();
                let mut newer = posts(&format!("{name}n").replace('_', ""), 2);
                for post in &mut newer {
                    post.published += Duration::days(1);
                }
                newer.append(&mut feed);
                // It goes on itself, or a new start takes over from it.
                let campaign = if again { campaign } else { Uuid::new_v4() };
                let next = profile
                    .run_on(campaign, 12, Until::Done, || newer.clone())
                    .await;
                assert_eq!(next.claim.job_id == job, again);
                if next.mode == "continued" {
                    profile
                        .run_on(Uuid::new_v4(), 12, Until::Done, || newer.clone())
                        .await;
                }
                assert_eq!(
                    profile.handled,
                    codes(&newer),
                    "settings {version}, {again}"
                );
            }
        }
    }
    museum.clear().await;
}

/// The names and the kinds of what is in it, without the values.
fn outline(value: &Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.clone(), outline(value)))
            .collect(),
        Value::Null => json!("nothing"),
        Value::Bool(_) => json!("yes or no"),
        Value::Number(_) => json!("number"),
        Value::String(_) => json!("text"),
        Value::Array(_) => json!("list"),
    }
}

/// What this version writes looks like something above. If it does not, see the top.
pub(super) async fn today_leaves_no_new_shape(world: &World) {
    let now = [
        world.config.clone(),
        world.config.saving_uncertain_photos(0.291).unwrap(),
    ];
    for config in now {
        let version = config.as_value()["config_version"].as_u64().unwrap();
        let known = SETTINGS.iter().any(|(number, _)| *number == version);
        assert!(known, "Add settings-{version}.json");
        assert_eq!(outline(config.as_value()), outline(&document(version)));
    }
    let museum = Museum::open(world, "old_shape").await;
    let shapes = shapes();
    // Everything that a job and its run hold. The times and numbers differ, their kinds do not.
    let row = async |job: Uuid| -> Value {
        let row = "SELECT jsonb_build_object('campaign',to_jsonb(campaigns)-'exhausted_at','job',to_jsonb(jobs)-ARRAY['selection_weight','started_at'],'run',to_jsonb(runs)-ARRAY['progress','resolved_config','finished_at'])
            FROM library.jobs JOIN library.campaigns ON campaigns.id=campaign_id JOIN library.job_runs runs ON runs.job_id=jobs.id WHERE jobs.id=$1";
        sqlx::query_scalar(row)
            .bind(job)
            .fetch_one(&world.pool)
            .await
            .unwrap()
    };
    let old = museum.put(&shapes[1]).await;
    let new = museum.claim(Uuid::new_v4(), Some(&old.profile), None).await;
    let today = row(new.unwrap().job_id).await;
    let before = row(museum.put(&shapes[1]).await.job).await;
    assert_eq!(outline(&today), outline(&before));
    for field in ["job_type", "execution_contract", "requested_by"] {
        assert_eq!(today["job"][field], before["job"][field]);
    }
    // Every state that the database knows for unfinished work stands above.
    let states: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT (regexp_matches(pg_get_constraintdef(oid),'''([a-z_]+)''::text','g'))[1] FROM pg_constraint
         WHERE conrelid IN ('library.jobs'::regclass,'library.receipts'::regclass) AND contype='c' AND conname LIKE '%state%'",
    )
    .fetch_all(&world.pool)
    .await
    .unwrap();
    let written: String = shapes
        .iter()
        .flat_map(|shape| shape.changes.iter().map(String::as_str))
        .collect();
    let elsewhere = [
        "queued",
        "succeeded",
        "failed",
        "cancelled",
        "retained",
        "staged_file",
        "archive_file",
        // With a computer that is at it right now. The other tests here have those.
        "leased",
        "running",
    ];
    assert!(states.len() > elsewhere.len());
    for state in &states {
        assert!(
            elsewhere.contains(&state.as_str()) || written.contains(&format!("'{state}'")),
            "Add a shape with {state}"
        );
    }
    museum.clear().await;
}
