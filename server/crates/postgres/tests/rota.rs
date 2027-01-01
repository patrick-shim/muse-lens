//! Ignored, explicitly socket-gated. The five profiles that the server draws for each computer,
//! through the runtime account. The rules alone are tested in `muselens-core/src/collection/rota`.
//! Run by tests/compact-library.sh --typed.
use muselens_core::{
    ErrorKind,
    collection::{chosen::ChosenStore, rota::RotaStore},
    contracts::{
        Validate,
        chosen::{ChosenChange, Every},
        pace::PaceAskRequest,
        rota::{RotaAfter, RotaAsk, RotaBecame, RotaNext, RotaState},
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
    /// A job of this profile: one that ended just now, or one that `began` at a computer and
    /// is not over.
    async fn job(&self, profile: i64, began: Option<Uuid>) -> Uuid {
        let state = if began.is_some() {
            "queued"
        } else {
            "succeeded"
        };
        let job: Uuid = sqlx::query_scalar(JOB)
            .bind(profile)
            .bind(self.config)
            .bind(state)
            .fetch_one(&self.owner)
            .await
            .unwrap();
        if let Some(computer) = began {
            sqlx::query(RUN)
                .bind(job)
                .bind(computer)
                .execute(&self.owner)
                .await
                .unwrap();
        }
        job
    }
    /// Ends the turn of this computer as a job of its profile does. Gives back the next one.
    async fn done(&self, computer: Uuid) -> RotaNext {
        let before = at(&self.next(computer).await);
        self.job(before.0, None).await;
        let next = self.next(computer).await;
        assert_ne!(at(&next), before);
        next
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
        assert_eq!(at(&again).1, 1);
    }
    restarted.pool.close().await;

    turns_end(&world, mac, pc, &first).await;
    computers_go_and_come(&world, [mac, pc, third], &first, free).await;
    beside_the_old_ways(&world, mac, pc).await;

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
    // A job of the profile ended, whoever did it: the next of the five.
    let (profile, _) = at(&first[0]);
    let second = world.done(mac).await;
    assert_eq!(at(&second).1, 2);
    assert_eq!(ids(&second), ids(&first[0]));
    assert!(second.five.iter().all(|one| one.had == (one.id == profile)));
    assert_eq!(world.next(mac).await.turn, second.turn);

    // Fifty posts were opened: the long rest of this computer began, and only its turn is over.
    let pace = PaceRepository::new(world.pool.clone(), vec![42; 64]).unwrap();
    let ask = PaceAskRequest::decode(json!({"login":"72000000001","wants":"nothing"})).unwrap();
    pace.ask(mac, Uuid::new_v4(), &ask).await.unwrap();
    world.run(REST, mac.to_string()).await;
    let third_turn = world.next(mac).await;
    assert_eq!(at(&third_turn).1, 3);
    assert_ne!(at(&third_turn).0, at(&second).0);
    for _ in 0..2 {
        assert_eq!(world.next(mac).await.turn, third_turn.turn);
    }
    assert_eq!(world.next(pc).await.turn, first[1].turn);
    // The pace goes on with its record as before.
    pace.ask(mac, Uuid::new_v4(), &ask).await.unwrap();
    assert_eq!(world.next(mac).await.turn, third_turn.turn);

    // What only the app knows it says with the number of the turn. Another number says nothing.
    let told = async |ask: RotaAsk| world.store().next(mac, &ask).await.unwrap();
    for number in [2, 4] {
        let same = told(after(number, RotaBecame::Unavailable)).await;
        assert_eq!(same.turn, third_turn.turn);
    }
    let fourth = told(after(3, RotaBecame::Unavailable)).await;
    assert_eq!(at(&fourth).1, 4);
    assert_eq!(
        told(after(3, RotaBecame::Unavailable)).await.turn,
        fourth.turn
    );
    // A wait for lists puts it behind the only other one that is left.
    let fifth = told(after(4, RotaBecame::Lists)).await;
    assert_eq!(at(&fifth).1, 5);
    assert_eq!(ids(&fifth).last(), Some(&at(&fourth).0));
    assert!(fifth.five.iter().filter(|one| !one.had).count() == 2);
    assert_eq!(told(after(4, RotaBecame::Lists)).await.turn, fifth.turn);
    // That one waits for lists too, and the turn stays where it is.
    assert_eq!(told(after(5, RotaBecame::Lists)).await.turn, fifth.turn);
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
    world.job(free, Some(pc)).await;
    world.done(mac).await;
    let next = world.done(mac).await;
    assert_eq!(at(&next).1, 7);
    assert!(!ids(&next).contains(&free));
    assert!(ids(&next).iter().all(|id| ids(&first[0]).contains(id)));
    // The PC was not heard of for four days. What it began is free, and the next five are new.
    world
        .run(
            "UPDATE library.clients SET last_seen_at=clock_timestamp()-interval '4 days' WHERE id=$1",
            pc,
        )
        .await;
    let mut next = next;
    for _ in 0..ids(&next).len() {
        next = world.done(mac).await;
    }
    assert!(ids(&next).contains(&free), "{next:?}");
    let state = world.state().await;
    assert!(state.computers.iter().all(|one| !one.silent));

    // It did not ask for four days either: its five are free for the others.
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
        taken.extend(ids(&next).into_iter().filter(|id| before.contains(id)));
    }
    assert!(!taken.is_empty());
    // It comes back and asks: what the Mac has now it does not take back.
    world
        .run(
            "UPDATE library.clients SET last_seen_at=clock_timestamp() WHERE id=$1",
            pc,
        )
        .await;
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
    if let Some(turn) = &without.turn {
        assert_eq!(turn.number, number + 1);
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

/// Many questions at once, and the sets and the switch beside it.
async fn beside_the_old_ways(world: &World, mac: Uuid, pc: Uuid) {
    let owner = &world.owner;
    // Many rounds of three computers that end a job and ask at once.
    let fourth = computer(owner, "Rota Fourth").await;
    for _ in 0..12 {
        let mut before = Vec::new();
        for computer in [mac, pc, fourth] {
            let (profile, number) = at(&world.next(computer).await);
            world.job(profile, None).await;
            before.push(number);
        }
        let asked = tokio::join!(world.next(mac), world.next(pc), world.next(fourth));
        let after = [asked.0, asked.1, asked.2].map(|answer| at(&answer).1);
        let next: Vec<u64> = before.iter().map(|number| number + 1).collect();
        assert_eq!(after.to_vec(), next);
        world.state().await;
    }
    let state = world.state().await;
    assert!(state.computers.iter().all(|one| one.turn.is_some()));

    // While the server draws, the sets of the computers stay and do not begin.
    let chosen = ChosenRepository::new(world.pool.clone());
    let lonely: i64 = sqlx::query_scalar(ANOTHER).fetch_one(owner).await.unwrap();
    let set = ChosenChange {
        profiles: vec![lonely],
        every: Every::Week,
        set: None,
        take: vec![],
        computer: None,
        was: None,
    };
    let own = chosen.choose(mac, &set).await.unwrap().own.unwrap();
    assert!(!own.due && !own.late && !own.profiles[0].left);
    assert_eq!(chosen.late().await.unwrap(), None);

    // Off again: every app collects as before, the sets begin, and the fives are kept for later.
    let off = world.store().switch(false, "owner").await.unwrap();
    assert!(!off.on && off.computers.len() == 3);
    assert!(!world.next(mac).await.on);
    let own = chosen.chosen(Some(mac)).await.unwrap().own.unwrap();
    assert!(own.due && !own.late);
    let kept = world.store().switch(true, "owner").await.unwrap();
    let fives = |state: &RotaState| -> Vec<Vec<i64>> {
        let five = |one: &muselens_core::contracts::rota::RotaComputer| {
            one.five.iter().map(|one| one.id).collect()
        };
        state.computers.iter().map(five).collect()
    };
    assert_eq!(fives(&kept), fives(&off));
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
const PROFILES: &str = "INSERT INTO library.profiles(username,download_folder_name,enabled,created_at,updated_at)
 SELECT 'rota.'||n,'rota.'||n,true,now()::text,now()::text FROM generate_series(1,16) n RETURNING id::bigint";
const CONFIG: &str =
    "INSERT INTO library.settings(category,name,revision_no,document,created_by,created_at)
 VALUES('policy','rota',1,'{}','fixture',clock_timestamp()) RETURNING id::bigint";
/// It comes later, and nobody ever collected from it.
const ANOTHER: &str =
    "INSERT INTO library.profiles(username,download_folder_name,enabled,created_at,updated_at)
 VALUES('rota.17','rota.17',true,now()::text,now()::text) RETURNING id::bigint";
/// A collection from this profile in this state, which began just now.
const JOB: &str = "INSERT INTO library.jobs(id,profile_id,job_type,config_revision_id,storage_location_key,profile_snapshot,
  config_overrides_snapshot,execution_contract,state,priority,not_before,requested_by,cancel_requested,created_at,started_at,finished_at)
 VALUES(gen_random_uuid(),$1,'sync',$2,'compact_fixture','{}','{}','fixture',$3,0,
  clock_timestamp(),'fixture',false,clock_timestamp(),clock_timestamp(),
  CASE WHEN $3='succeeded' THEN clock_timestamp() END) RETURNING id";
/// The computer that worked on it and let it go.
const RUN: &str = "INSERT INTO library.job_runs(id,job_id,attempt_number,agent_id,browser_name,resolved_config,
  resolved_config_sha256,storage_snapshot,state,fence_generation,lease_token_sha256,lease_expires_at,progress,
  started_at,last_heartbeat_at,finished_at,browser_slot)
 VALUES(gen_random_uuid(),$1,1,$2,'chrome','{}','x','{}','released',1,decode(repeat('00',32),'hex'),
  clock_timestamp(),'{}',clock_timestamp(),clock_timestamp(),clock_timestamp(),1)";
/// The fiftieth post of this computer was allowed just now, as the pace writes it.
const REST: &str = "UPDATE library.settings SET document=jsonb_set(document,'{slices}',
  coalesce(document->'slices','{}')||jsonb_build_object($1::text,jsonb_build_object('opened',50,
   'last',floor(extract(epoch FROM clock_timestamp()))::bigint,
   'until',floor(extract(epoch FROM clock_timestamp()))::bigint+5000)))
 WHERE category='pace_together' AND name='all'";
