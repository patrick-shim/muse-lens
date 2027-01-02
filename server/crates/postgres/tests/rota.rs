//! Ignored, explicitly socket-gated. The five profiles that the server draws for each computer,
//! through the runtime account. The rules alone are tested in `muselens-core/src/collection/rota`.
//! Run by tests/compact-library.sh --typed.
use muselens_core::{
    ErrorKind,
    collection::{chosen::ChosenStore, rota::RotaStore},
    contracts::{
        Validate,
        chosen::{ChosenChange, ChosenNow, Every},
        pace::PaceAskRequest,
        rota::{RotaAfter, RotaAsk, RotaBecame, RotaNext, RotaOpen, RotaState, RotaWhy},
    },
    services::control::Pace,
};
use muselens_postgres::collection::{
    chosen::ChosenRepository, pace::PaceRepository, rota::RotaRepository,
};
use serde_json::json;
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::collections::BTreeSet;
use uuid::Uuid;

async fn pool_as(role: &str) -> PgPool {
    let socket = std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
        .expect("Explicit disposable socket is required for this ignored test");
    let options = PgConnectOptions::new()
        .socket(&socket)
        .port(5432)
        .username(role)
        .database("muselens_review")
        .ssl_mode(PgSslMode::Disable);
    PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await
        .unwrap()
}
async fn computer(owner: &PgPool, name: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO library.clients(id,kind,name,os_name,protocol_version,enabled,created_at,last_seen_at)
         VALUES($1,'desktop',$2,'macos',1,true,clock_timestamp(),clock_timestamp())",
    )
    .bind(id)
    .bind(name)
    .execute(owner)
    .await
    .unwrap();
    id
}
const NOTHING: RotaAsk = RotaAsk { after: None };
fn after(turn: u64, became: RotaBecame) -> RotaAsk {
    RotaAsk {
        after: Some(RotaAfter { turn, became }),
    }
}
fn at(answer: &RotaNext) -> (i64, u64) {
    let turn = answer.turn.as_ref().expect("a turn");
    (turn.profile, turn.number)
}
fn ids(answer: &RotaNext) -> Vec<i64> {
    answer.five.iter().map(|one| one.id).collect()
}
/// No profile is at two computers that still ask, and each is at one of its own.
fn apart(state: &RotaState) {
    let mut seen = BTreeSet::new();
    for one in state.computers.iter().filter(|one| !one.silent) {
        assert!(one.five.len() <= state.most);
        for profile in &one.five {
            assert!(
                !profile.username.starts_with("unfit"),
                "no app can choose it"
            );
            assert!(
                seen.insert(profile.id),
                "{} is at two computers",
                profile.id
            );
        }
        if let Some(turn) = &one.turn {
            let own = one.five.iter().find(|profile| profile.id == turn.profile);
            assert!(own.is_some_and(|profile| !profile.had));
        }
    }
}

struct World {
    owner: PgPool,
    pool: PgPool,
    config: i64,
}
impl World {
    /// As after a new start of the server: nothing is kept but the database.
    fn store(&self) -> RotaRepository {
        RotaRepository::new(self.pool.clone())
    }
    async fn next(&self, computer: Uuid) -> RotaNext {
        self.store().next(computer, &NOTHING).await.unwrap()
    }
    async fn state(&self) -> RotaState {
        let state = self.store().state().await.unwrap();
        apart(&state);
        state
    }
    /// A job of this profile in this state. `run`: the computer that worked on it last, and
    /// how many seconds ago. It began then.
    async fn job(&self, profile: i64, state: &str, run: Option<(Uuid, f64)>) -> Uuid {
        self.job_of(profile, state, run, None).await
    }
    async fn job_of(
        &self,
        profile: i64,
        state: &str,
        run: Option<(Uuid, f64)>,
        campaign: Option<Uuid>,
    ) -> Uuid {
        let job: Uuid = sqlx::query_scalar(JOB)
            .bind(profile)
            .bind(self.config)
            .bind(state)
            .bind(campaign)
            .bind(run.map(|(_, ago)| ago))
            .fetch_one(&self.owner)
            .await
            .unwrap();
        if let Some((computer, ago)) = run {
            sqlx::query(RUN)
                .bind(job)
                .bind(computer)
                .bind(ago)
                .execute(&self.owner)
                .await
                .unwrap();
            self.run(OPENED, job).await;
        }
        job
    }
    /// What this computer asked for: a run of all profiles, or of this one alone.
    async fn campaign(&self, computer: Uuid, alone: Option<&str>) -> Uuid {
        let campaign = sqlx::query_scalar(CAMPAIGN)
            .bind(computer)
            .bind(alone)
            .bind(self.config)
            .fetch_one(&self.owner);
        campaign.await.unwrap()
    }
    /// As a claim by name ends work that was left (jobs_07.sql).
    async fn cancel(&self, job: Uuid) {
        let sql = include_str!("../sql/compact/jobs/jobs_07.sql");
        let done = sqlx::query(sql).bind(vec![job]).execute(&self.owner).await;
        assert_eq!(done.unwrap().rows_affected(), 1);
    }
    /// Ends the turn of this computer as a job of its profile does that it worked on. Gives back
    /// the next one.
    async fn done(&self, computer: Uuid) -> RotaNext {
        let before = at(&self.next(computer).await);
        self.job(before.0, "succeeded", Some((computer, 0.0))).await;
        let next = self.next(computer).await;
        assert_ne!(at(&next), before);
        assert!(at(&next).1 > before.1);
        assert_eq!(next.ended, Some(RotaWhy::Job));
        next
    }
    /// A visit of this computer read the list and found only what is known.
    async fn nothing_new(&self, computer: Uuid, state: &str) -> (i64, RotaNext) {
        let known = "job_state='history_terminal',discovery_disposition='known_terminal'";
        self.visit(computer, state, known).await
    }
    /// A visit whose one post came to this.
    async fn visit(&self, computer: Uuid, state: &str, post: &str) -> (i64, RotaNext) {
        let (profile, _) = at(&self.next(computer).await);
        let job = self.job(profile, state, Some((computer, 0.0))).await;
        let sql =
            format!("UPDATE library.job_posts SET carousel_complete=false,{post} WHERE job_id=$1");
        self.run(&sql, job).await;
        (profile, self.next(computer).await)
    }
    /// Whether it has a turn of this computer again on the same day.
    async fn again(&self, computer: Uuid, profile: i64) -> bool {
        let mut seen = false;
        for _ in 0..30 {
            seen |= at(&self.done(computer).await).0 == profile;
        }
        seen
    }
    /// Sets a time of the stored record back by so many days.
    async fn ago(&self, path: &[String], days: i64) {
        let set = "UPDATE library.settings SET document=jsonb_set(document,$1::text[],to_jsonb(floor(extract(epoch FROM clock_timestamp()))::bigint-86400*$2))
          WHERE category='chosen' AND name='rota'";
        sqlx::query(set)
            .bind(path)
            .bind(days)
            .execute(&self.owner)
            .await
            .unwrap();
    }
    async fn run<T>(&self, sql: &str, value: T)
    where
        T: sqlx::Type<sqlx::Postgres> + for<'q> sqlx::Encode<'q, sqlx::Postgres> + Send,
    {
        let done = sqlx::query(sql).bind(value).execute(&self.owner).await;
        done.unwrap();
    }
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn the_server_draws_five_profiles_for_each_computer() {
    let owner = pool_as("postgres").await;
    // The other suites have profiles of their own, which are no part of this.
    let others: Vec<i64> = sqlx::query_scalar(
        "UPDATE library.profiles SET enabled=false WHERE enabled AND username NOT LIKE 'rota.%' RETURNING id::bigint",
    )
    .fetch_all(&owner)
    .await
    .unwrap();
    let profiles: Vec<i64> = sqlx::query_scalar(PROFILES)
        .fetch_all(&owner)
        .await
        .unwrap();
    sqlx::query(UNFIT).execute(&owner).await.unwrap();
    let config: i64 = sqlx::query_scalar(CONFIG).fetch_one(&owner).await.unwrap();
    let world = World {
        pool: pool_as("muselens_runtime").await,
        owner,
        config,
    };
    let owner = &world.owner;
    let [mac, pc, third] = [
        computer(owner, "Rota Mac").await,
        computer(owner, "Rota PC").await,
        computer(owner, "Rota Third").await,
    ];

    // It is off until the owner turns it on, and nothing is kept until then.
    let off = world.next(mac).await;
    assert!(!off.on && off.turn.is_none() && off.five.is_empty());
    assert_eq!((off.again_at, off.ended, off.open), (None, None, None));
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM library.settings WHERE category='chosen' AND name='rota'",
    )
    .fetch_one(owner)
    .await
    .unwrap();
    assert_eq!(kept, 0);
    let on = world.store().switch(true, "owner").await.unwrap();
    assert!(on.on && on.computers.is_empty());
    assert_eq!((on.most, on.profiles), (5, 16));
    let again = world.store().switch(true, "owner").await.unwrap();
    assert_eq!(again.since, on.since);
    let nobody = world.store().next(Uuid::new_v4(), &NOTHING).await;
    assert_eq!(nobody.unwrap_err().kind, ErrorKind::NotFound);

    // Three computers ask at the same moment, and no profile is at two of them.
    let first = tokio::join!(world.next(mac), world.next(pc), world.next(third));
    let first = [first.0, first.1, first.2];
    let all: BTreeSet<i64> = first.iter().flat_map(ids).collect();
    assert_eq!(all.len(), 15);
    assert!(all.iter().all(|id| profiles.contains(id)));
    assert!(first.iter().all(|one| one.on && ids(one).len() == 5));
    let state = world.state().await;
    assert_eq!(state.computers.len(), 3);
    let free = *profiles.iter().find(|id| !all.contains(id)).unwrap();

    // The answer was lost, or the app or the server began anew: the same once more.
    let restarted = World {
        owner: owner.clone(),
        pool: pool_as("muselens_runtime").await,
        config,
    };
    for (computer, before) in [mac, pc, third].into_iter().zip(&first) {
        let again = restarted.next(computer).await;
        assert_eq!((&again.turn, &again.five), (&before.turn, &before.five));
        assert_eq!((again.ended, again.again_at), (None, None));
    }
    restarted.pool.close().await;
    // The turns are counted over all computers.
    let numbers: BTreeSet<u64> = first.iter().map(|one| at(one).1).collect();
    assert_eq!(numbers, BTreeSet::from([1, 2, 3]));

    turns_end(&world, mac, pc, &first).await;
    computers_go_and_come(&world, [mac, pc, third], &first, free).await;
    only_its_own_work_ends_a_turn(&world, mac).await;
    beside_the_picks_of_the_owners(&world, mac, pc).await;
    beside_the_old_ways(&world, mac, pc).await;
    a_record_that_cannot_be_read(&world, mac).await;

    // Leave the database as the other suites expect it.
    world
        .run(
            "UPDATE library.profiles SET enabled=true WHERE id=ANY($1)",
            others,
        )
        .await;
    world
        .run(
            "UPDATE library.profiles SET enabled=false WHERE username LIKE $1",
            "rota.%",
        )
        .await;
    world
        .run(
            "UPDATE library.settings SET document=document #- ARRAY['slices',$1] WHERE category='pace_together'",
            mac.to_string(),
        )
        .await;
}

/// A turn is over after a job, the long rest, or what the app tells. Nothing else ends it.
async fn turns_end(world: &World, mac: Uuid, pc: Uuid, first: &[RotaNext; 3]) {
    // A job of the profile ended that this computer worked on: the next of the five.
    let (profile, _) = at(&first[0]);
    let second = world.done(mac).await;
    assert_eq!(at(&second).1, 4);
    assert_eq!(ids(&second), ids(&first[0]));
    assert!(second.five.iter().all(|one| one.had == (one.id == profile)));
    assert_eq!(world.next(mac).await.turn, second.turn);

    // Fifty posts were opened: the long rest of this computer began, and only its turn is over.
    let pace = PaceRepository::new(world.pool.clone(), vec![42; 64]).unwrap();
    let ask = PaceAskRequest::decode(json!({"login":"72000000001","wants":"nothing"})).unwrap();
    pace.ask(mac, Uuid::new_v4(), &ask).await.unwrap();
    let begun = world.job(at(&second).0, "queued", Some((mac, 0.0))).await;
    world.run(REST, mac.to_string()).await;
    let third_turn = world.next(mac).await;
    world.cancel(begun).await;
    assert_eq!(at(&third_turn).1, 5);
    assert_ne!(at(&third_turn).0, at(&second).0);
    assert_eq!(third_turn.ended, Some(RotaWhy::Rest));
    assert!(
        third_turn
            .rests_until
            .is_some_and(|until| until > third_turn.now)
    );
    assert_eq!(world.next(pc).await.rests_until, None);
    for _ in 0..2 {
        assert_eq!(world.next(mac).await.turn, third_turn.turn);
    }
    assert_eq!(world.next(pc).await.turn, first[1].turn);
    // The pace goes on with its record as before.
    pace.ask(mac, Uuid::new_v4(), &ask).await.unwrap();
    assert_eq!(world.next(mac).await.turn, third_turn.turn);

    // What only the app knows it says with the number of the turn. Another number says nothing.
    let told = async |ask: RotaAsk| world.store().next(mac, &ask).await.unwrap();
    for number in [4, 6] {
        let same = told(after(number, RotaBecame::Unavailable)).await;
        assert_eq!(same.turn, third_turn.turn);
    }
    let fourth = told(after(5, RotaBecame::Unavailable)).await;
    assert_eq!(at(&fourth).1, 6);
    assert_eq!(fourth.ended, Some(RotaWhy::Unavailable));
    assert_eq!(
        told(after(5, RotaBecame::Unavailable)).await.turn,
        fourth.turn
    );
    // A wait for lists puts it behind the only other one that is left.
    let fifth = told(after(6, RotaBecame::Lists)).await;
    assert_eq!(at(&fifth).1, 7);
    assert_eq!(fifth.ended, Some(RotaWhy::Lists));
    assert_eq!(ids(&fifth).last(), Some(&at(&fourth).0));
    assert!(fifth.five.iter().filter(|one| !one.had).count() == 2);
    assert_eq!(told(after(6, RotaBecame::Lists)).await.turn, fifth.turn);
    // That one waits for lists too, and the turn stays where it is.
    assert_eq!(told(after(7, RotaBecame::Lists)).await.turn, fifth.turn);
}

/// Work that was begun elsewhere, a computer that is silent and comes back, profiles that go,
/// and a computer that is removed.
async fn computers_go_and_come(
    world: &World,
    computers: [Uuid; 3],
    first: &[RotaNext; 3],
    free: i64,
) {
    let [mac, pc, third] = computers;
    // The profile that nobody has was begun at the PC, so the Mac does not get it: it takes from
    // its last five, as the others are at the other computers.
    world.job(free, "queued", Some((pc, 0.0))).await;
    world.done(mac).await;
    let next = world.done(mac).await;
    assert!(!ids(&next).contains(&free));
    assert!(ids(&next).iter().all(|id| ids(&first[0]).contains(id)));
    // The app of the PC is open, so it is heard of, but it has not worked on that for four
    // days. It still asks, so what it began stays with it.
    world
        .run(
            "UPDATE library.job_runs SET started_at=clock_timestamp()-interval '4 days',
              last_heartbeat_at=clock_timestamp()-interval '4 days' WHERE agent_id=$1",
            pc,
        )
        .await;
    let mut next = next;
    for _ in 0..ids(&next).len() {
        next = world.done(mac).await;
    }
    assert!(!ids(&next).contains(&free), "{next:?}");
    let state = world.state().await;
    assert!(state.computers.iter().all(|one| !one.silent));

    // It did not ask for four days either: that work and its five are free for the others.
    world
        .ago(&["computers".into(), pc.to_string(), "asked".into()], 4)
        .await;
    let state = world.state().await;
    let silent: Vec<&str> = state
        .computers
        .iter()
        .filter(|one| one.silent)
        .map(|one| &*one.name)
        .collect();
    assert_eq!(silent, ["Rota PC"]);
    let before = ids(&first[1]);
    let mut taken = BTreeSet::new();
    for _ in 0..3 {
        for _ in 0..ids(&next).len() {
            next = world.done(mac).await;
        }
        let new = |id: &i64| before.contains(id) || *id == free;
        taken.extend(ids(&next).into_iter().filter(new));
    }
    assert!(taken.contains(&free) && taken.len() > 1, "{taken:?}");
    // It comes back and asks: what the Mac has now it does not take back.
    let back = world.next(pc).await;
    assert!(back.turn.is_some());
    let mine = ids(&world.next(mac).await);
    assert!(ids(&back).iter().all(|id| !mine.contains(id)));
    world.state().await;

    // A profile is switched off in its turn, and one is deleted that waits.
    let now = world.next(pc).await;
    let (current, number) = at(&now);
    let waits = ids(&now).into_iter().find(|id| *id != current);
    let waits = waits.unwrap_or(i64::MAX);
    world
        .run(
            "UPDATE library.profiles SET enabled=false WHERE id=$1",
            current,
        )
        .await;
    world
        .run(
            "UPDATE library.profiles SET enabled=false,deleted_at=clock_timestamp() WHERE id=$1",
            waits,
        )
        .await;
    let without = world.next(pc).await;
    assert!(!ids(&without).contains(&current) && !ids(&without).contains(&waits));
    assert_eq!(without.ended, Some(RotaWhy::Away));
    if let Some(turn) = &without.turn {
        assert!(turn.number > number);
    } else {
        assert!(without.again_at.is_some_and(|again| again > without.now));
    }
    world
        .run(
            "UPDATE library.profiles SET enabled=true WHERE id=$1",
            current,
        )
        .await;

    // A computer that was removed keeps nothing.
    world
        .run(
            "UPDATE library.clients SET enabled=false,revoked_at=clock_timestamp() WHERE id=$1",
            third,
        )
        .await;
    assert_eq!(world.state().await.computers.len(), 2);
    let gone = world.store().next(third, &NOTHING).await;
    assert_eq!(gone.unwrap_err().kind, ErrorKind::NotFound);
}

/// A job that ended says nothing of a turn unless this computer worked on it within the turn.
async fn only_its_own_work_ends_a_turn(world: &World, mac: Uuid) {
    let owner = &world.owner;
    let old = computer(owner, "Rota Old").await;
    let (profile, number) = at(&world.next(mac).await);
    let same = async |what: &str| {
        let now = world.next(mac).await;
        assert_eq!(at(&now), (profile, number), "{what}");
        now
    };
    // An app of before asks for a run of all, and the claim leaves out what is drawn: its job
    // of this profile, which never began, is cancelled.
    let all = world.campaign(old, None).await;
    let waiting = world.job_of(profile, "queued", None, Some(all)).await;
    assert_eq!(same("a job that never began").await.open, None);
    let left: Vec<Uuid> = sqlx::query_scalar(include_str!("../sql/compact/jobs/leave_chosen.sql"))
        .bind(all)
        .bind(vec![profile])
        .fetch_all(owner)
        .await
        .unwrap();
    assert_eq!(left, vec![waiting]);
    same("a job that never began and was cancelled").await;
    // Another computer worked on it just now and was removed. A claim by name takes that over.
    let gone = computer(owner, "Rota Gone").await;
    let removed =
        "UPDATE library.clients SET enabled=false,revoked_at=clock_timestamp() WHERE id=$1";
    world.run(removed, gone).await;
    let begun = world.job(profile, "queued", Some((gone, 0.0))).await;
    same("work of a computer that is gone").await;
    world.cancel(begun).await;
    same("work of another computer that was cancelled").await;
    // What this computer began in a turn of before, and left.
    let left = world.job(profile, "queued", Some((mac, 3_600.0))).await;
    same("its own work of before").await;
    world.cancel(left).await;
    same("its own work of before that was cancelled").await;
    // It works on the profile now. The answer names that work, so that the app goes on with it.
    let alone = world.campaign(mac, Some("sample.account")).await;
    let begun = world
        .job_of(profile, "queued", Some((mac, 0.0)), Some(alone))
        .await;
    let open = RotaOpen {
        campaign: alone,
        job: begun,
    };
    assert_eq!(same("its own work").await.open, Some(open));
    // An app of before begins anew all the same: the job that it leaves says nothing while
    // the new one is there.
    world.cancel(begun).await;
    let anew = world.campaign(mac, Some("sample.account")).await;
    let again = world.job_of(profile, "queued", None, Some(anew)).await;
    let open = RotaOpen {
        campaign: anew,
        job: again,
    };
    assert_eq!(same("begun anew").await.open, Some(open));
    // The owner ends that too, and nothing comes after it: the turn is over, as this computer
    // worked on the profile in it.
    world.cancel(again).await;
    let next = world.next(mac).await;
    assert_ne!(at(&next).0, profile);
    assert_eq!((next.ended, &next.open), (Some(RotaWhy::Job), &None));

    // A job that was running when the turn began, and that ends as it should, ends the turn.
    let (profile, number) = at(&next);
    let running = world.job(profile, "running", Some((mac, 3_600.0))).await;
    assert_eq!(at(&world.next(mac).await), (profile, number));
    world
        .run(
            "UPDATE library.job_runs SET last_heartbeat_at=clock_timestamp() WHERE job_id=$1",
            running,
        )
        .await;
    assert_eq!(at(&world.next(mac).await), (profile, number));
    world
        .run(
            "UPDATE library.jobs SET state='succeeded',finished_at=clock_timestamp() WHERE id=$1",
            running,
        )
        .await;
    let next = world.next(mac).await;
    assert_ne!(at(&next).0, profile);
    assert_eq!(next.ended, Some(RotaWhy::Job));
    world.run(removed, old).await;
}

/// The owner of a computer picks profiles there himself. He is told what is drawn for another
/// computer, and what he picked is not drawn for another.
async fn beside_the_picks_of_the_owners(world: &World, mac: Uuid, pc: Uuid) {
    let chosen = ChosenRepository::new(world.pool.clone());
    let mine = world.next(mac).await;
    let (profile, _) = at(&mine);
    let begin = |profiles: Vec<i64>, begin| ChosenNow { profiles, begin };
    let told = chosen.picked(pc, &begin(vec![profile], true)).await;
    let told = told.unwrap();
    assert_eq!(told.elsewhere.len(), 1);
    let there = &told.elsewhere[0];
    assert_eq!((there.id, &*there.computer), (profile, "Rota Mac"));
    assert!(there.drawn && !there.own && there.set.is_none());
    assert!(chosen.chosen(Some(mac)).await.unwrap().picked.is_empty());
    // Its own are its own.
    let own = chosen.picked(mac, &begin(vec![profile], true)).await;
    assert!(own.unwrap().elsewhere.is_empty());
    chosen.picked(mac, &begin(vec![], false)).await.unwrap();
    // He begins it all the same: that counts, and the turn of the other computer stays.
    let lonely: i64 = sqlx::query_scalar(ANOTHER)
        .bind("rota.18")
        .fetch_one(&world.owner)
        .await
        .unwrap();
    let both = chosen
        .picked(pc, &begin(vec![profile, lonely], false))
        .await;
    assert!(both.unwrap().elsewhere.is_empty());
    assert_eq!(world.next(mac).await.turn, mine.turn);
    // The other one that he picked there waited longest of all, and is not drawn all the same.
    let mut next = mine;
    for _ in 0..2 {
        for _ in 0..ids(&next).len() {
            next = world.done(mac).await;
        }
        assert!(!ids(&next).contains(&lonely), "{next:?}");
    }
    chosen.picked(pc, &begin(vec![], false)).await.unwrap();
    world
        .run(
            "UPDATE library.profiles SET enabled=false WHERE id=$1",
            lonely,
        )
        .await;
}

/// What is stored cannot be read. The sets and the claims go on as if it were off, and the owner
/// is told.
async fn a_record_that_cannot_be_read(world: &World, mac: Uuid) {
    let owner = &world.owner;
    let chosen = ChosenRepository::new(world.pool.clone());
    // It is off here. A question takes none of the locks then.
    let mut held = owner.begin().await.unwrap();
    let locks = "SELECT pg_advisory_xact_lock(1144711904),
      pg_advisory_xact_lock(hashtextextended('muselens.chosen',0))";
    sqlx::query(locks).execute(&mut *held).await.unwrap();
    let asked = tokio::time::timeout(std::time::Duration::from_secs(5), world.next(mac));
    assert!(!asked.await.expect("a question waits while it is off").on);
    held.rollback().await.unwrap();

    world
        .run(
            "UPDATE library.settings SET document=$1::jsonb WHERE category='chosen' AND name='rota'",
            r#"{"on":true,"computers":[]}"#,
        )
        .await;
    assert!(chosen.late().await.is_ok());
    assert!(chosen.chosen(Some(mac)).await.is_ok());
    let asked = world.next(mac).await;
    assert!(!asked.on && asked.turn.is_none());
    let state = world.store().state().await.unwrap();
    assert!(state.unreadable && !state.on && state.computers.is_empty());
    // Turning it on or off begins anew.
    let anew = world.store().switch(false, "owner").await.unwrap();
    assert!(!anew.unreadable && !anew.on);
    assert!(!world.store().state().await.unwrap().unreadable);
}

/// Many questions at once, and the sets and the switch beside it.
async fn beside_the_old_ways(world: &World, mac: Uuid, pc: Uuid) {
    let owner = &world.owner;
    // Many rounds of three computers that end a job and ask at once.
    let fourth = computer(owner, "Rota Fourth").await;
    for _ in 0..12 {
        let mut before = Vec::new();
        for computer in [mac, pc, fourth] {
            let (profile, number) = at(&world.next(computer).await);
            world.job(profile, "succeeded", Some((computer, 0.0))).await;
            before.push(number);
        }
        let asked = tokio::join!(world.next(mac), world.next(pc), world.next(fourth));
        let after = [asked.0, asked.1, asked.2].map(|answer| at(&answer).1);
        let most = *before.iter().max().unwrap();
        assert!(after.iter().all(|number| *number > most), "{after:?}");
        assert_eq!(BTreeSet::from(after).len(), 3);
        world.state().await;
    }
    let state = world.state().await;
    assert!(state.computers.iter().all(|one| one.turn.is_some()));

    // While the server draws, the sets of the computers stay and do not begin.
    let chosen = ChosenRepository::new(world.pool.clone());
    let lonely: i64 = sqlx::query_scalar(ANOTHER)
        .bind("rota.17")
        .fetch_one(owner)
        .await
        .unwrap();
    let set = ChosenChange {
        profiles: vec![lonely],
        every: Every::Week,
        set: None,
        take: vec![],
        computer: None,
        was: None,
    };
    let answer = chosen.choose(mac, &set).await.unwrap();
    assert!(answer.drawn && chosen.chosen(None).await.unwrap().drawn);
    let own = answer.own.unwrap();
    assert!(!own.due && !own.late && !own.profiles[0].left);
    assert_eq!(chosen.late().await.unwrap(), None);

    // Off again: every app collects as before, the sets begin, and the fives are kept for later.
    let off = world.store().switch(false, "owner").await.unwrap();
    assert!(!off.on && off.computers.len() == 3);
    assert!(!world.next(mac).await.on);
    let answer = chosen.chosen(Some(mac)).await.unwrap();
    assert!(!answer.drawn);
    let own = answer.own.unwrap();
    assert!(own.due && !own.late);
    let kept = world.store().switch(true, "owner").await.unwrap();
    let fives = |state: &RotaState| -> Vec<Vec<i64>> {
        let five = |one: &muselens_core::contracts::rota::RotaComputer| {
            one.five.iter().map(|one| one.id).collect()
        };
        state.computers.iter().map(five).collect()
    };
    assert_eq!(fives(&kept), fives(&off));

    // Where nothing was new nobody looks again on that day, and then it comes again.
    let (quiet, next) = world.nothing_new(mac, "succeeded").await;
    assert_eq!(next.ended, Some(RotaWhy::Job));
    assert!(!world.again(mac, quiet).await);
    world.ago(&["empty".into(), quiet.to_string()], 1).await;
    assert!(world.again(mac, quiet).await);
    // One that failed before its profile was looked through says nothing of it.
    let (failed, next) = world.nothing_new(mac, "failed").await;
    assert_eq!(next.ended, Some(RotaWhy::Job));
    assert!(world.again(mac, failed).await);
    // Posts are left that the visit did not come to: it goes on with them on the same day.
    let left = "job_state='deferred_limit'";
    let (more, _) = world.visit(mac, "succeeded", left).await;
    assert!(world.again(mac, more).await);
    // Only one is left, whose page fails each time.
    let broken = "job_state='deferred_limit',defer_reason='page_failed'";
    let (broken, _) = world.visit(mac, "succeeded", broken).await;
    assert!(!world.again(mac, broken).await);
    // All that was new was published after the job was made, as during a night over which it stood.
    // The next job takes it. What the owner's range of dates leaves out is never taken.
    let outside = "job_state='outside_window',published_at_utc=now()";
    let (later, _) = (world.visit(mac, "succeeded", &format!("{outside}+interval '1 hour'"))).await;
    assert!(world.again(mac, later).await);
    let (beyond, _) =
        (world.visit(mac, "succeeded", &format!("{outside}-interval '1 hour'"))).await;
    assert!(!world.again(mac, beyond).await);
    world.store().switch(false, "owner").await.unwrap();
    chosen
        .choose(
            mac,
            &ChosenChange {
                profiles: vec![],
                ..set
            },
        )
        .await
        .unwrap();
}

/// Sixteen that no other suite has.
const PROFILES: &str = "INSERT INTO library.profiles(username,download_folder_name,enabled,created_at,updated_at,settings_updated_at)
 SELECT 'rota.'||n,'rota.'||n,true,now()::text,now()::text,now() FROM generate_series(1,16) n RETURNING id::bigint";
const CONFIG: &str =
    "INSERT INTO library.settings(category,name,revision_no,document,created_by,created_at)
 VALUES('policy','rota',1,'{}','fixture',clock_timestamp()) RETURNING id::bigint";
/// One whose settings were never saved, and one without a folder. They waited longest of all.
const UNFIT: &str = "INSERT INTO library.profiles(username,download_folder_name,enabled,created_at,updated_at,settings_updated_at)
 VALUES('unfit.1','unfit.1',true,now()::text,now()::text,NULL),('unfit.2',NULL,true,now()::text,now()::text,now())";
/// It comes later, and nobody ever collected from it.
const ANOTHER: &str =
    "INSERT INTO library.profiles(username,download_folder_name,enabled,created_at,updated_at,settings_updated_at)
 VALUES($1,$1,true,now()::text,now()::text,now()) RETURNING id::bigint";
/// What a computer asked for: all profiles, or the one of this name.
const CAMPAIGN: &str =
    "INSERT INTO library.campaigns(id,agent_id,profile_username,config_revision_id,
  storage_location_key,state,profile_count,created_at)
 VALUES(gen_random_uuid(),$1,$2,$3,'compact_fixture','open',1,clock_timestamp()) RETURNING id";
/// A collection from this profile in this state. With $5 it began so many seconds ago.
const JOB: &str = "INSERT INTO library.jobs(id,campaign_id,campaign_position,profile_id,job_type,config_revision_id,
  storage_location_key,profile_snapshot,config_overrides_snapshot,execution_contract,state,priority,not_before,
  requested_by,cancel_requested,created_at,started_at,finished_at)
 VALUES(gen_random_uuid(),$4,CASE WHEN $4::uuid IS NOT NULL THEN 1 END,$1,'sync',$2,'compact_fixture','{}','{}',
  'fixture',$3,0,clock_timestamp(),'fixture',false,clock_timestamp(),
  clock_timestamp()-make_interval(secs=>$5::float8),
  CASE WHEN $3 IN('succeeded','failed') THEN clock_timestamp() END) RETURNING id";
/// The browser opened one post for this job.
const OPENED: &str = "WITH post AS (INSERT INTO library.posts(profile_id,shortcode,canonical_url,discovery_order,source,
   status,carousel_complete,force_rescan,attempts,discovered_at,last_seen_at,updated_at)
  SELECT profile_id,'rota-'||id,'https://example.com/'||id,1,'fixture','completed',true,false,1,now()::text,now()::text,now()::text
  FROM library.jobs WHERE id=$1 RETURNING id)
 INSERT INTO library.job_posts(job_id,scan_id,post_id,discovery_position,discovery_disposition,frontier_member,
  job_state,carousel_complete,inspected_at,created_at,updated_at,membership_state)
 SELECT $1,1,post.id,1,'new',false,'accepted',true,clock_timestamp(),clock_timestamp(),clock_timestamp(),'verified' FROM post";
/// The computer that worked on it so many seconds ago, and let it go.
const RUN: &str = "INSERT INTO library.job_runs(id,job_id,attempt_number,agent_id,browser_name,resolved_config,
  resolved_config_sha256,storage_snapshot,state,fence_generation,lease_token_sha256,lease_expires_at,progress,
  started_at,last_heartbeat_at,finished_at,browser_slot)
 VALUES(gen_random_uuid(),$1,1,$2,'chrome','{}','x','{}','released',1,decode(repeat('00',32),'hex'),
  clock_timestamp(),'{}',clock_timestamp()-make_interval(secs=>$3::float8),
  clock_timestamp()-make_interval(secs=>$3::float8),clock_timestamp(),1)";
/// The fiftieth post of this computer was allowed just now, as the pace writes it.
const REST: &str = "UPDATE library.settings SET document=jsonb_set(document,'{slices}',
  coalesce(document->'slices','{}')||jsonb_build_object($1::text,jsonb_build_object('opened',50,
   'last',floor(extract(epoch FROM clock_timestamp()))::bigint,
   'rested',floor(extract(epoch FROM clock_timestamp()))::bigint,
   'until',floor(extract(epoch FROM clock_timestamp()))::bigint+5000)))
 WHERE category='pace_together' AND name='all'";
