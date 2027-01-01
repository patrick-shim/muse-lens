//! Ignored, explicitly socket-gated. The profiles that a computer collects from by itself,
//! through the runtime account. The rules alone are tested in `muselens-core/src/chosen`.
//! Run by tests/compact-library.sh --typed.
use muselens_core::{
    ErrorKind,
    collection::chosen::{ChosenStore, Leaves},
    contracts::chosen::Every,
    contracts::chosen::{Chosen, ChosenBefore, ChosenChange, ChosenLeft, ChosenNow, ChosenPassed},
    services::control::AgentAdministration,
};
use muselens_postgres::{
    collection::chosen::ChosenRepository, computers::agents::AgentAdministrationRepository,
};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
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
        "INSERT INTO library.clients(id,kind,name,os_name,protocol_version,enabled,created_at)
         VALUES($1,'desktop',$2,'macos',1,true,clock_timestamp())",
    )
    .bind(id)
    .bind(name)
    .execute(owner)
    .await
    .unwrap();
    id
}
fn change(profiles: &[i64], take: &[i64]) -> ChosenChange {
    ChosenChange {
        profiles: profiles.to_vec(),
        every: Every::TwoWeeks,
        set: None,
        take: take.to_vec(),
        computer: None,
        was: None,
    }
}
/// Its profiles with whether they are left, whether it is due, and whether it is late.
fn own(chosen: &Chosen) -> (Vec<(i64, bool)>, bool, bool) {
    let own = chosen.own.as_ref().unwrap();
    let profiles = own.profiles.iter().map(|one| (one.id, one.left));
    (profiles.collect(), own.due, own.late)
}

#[tokio::test]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn two_computers_share_the_profiles_and_the_jobs_say_what_is_done() {
    let owner = pool_as("postgres").await;
    let store = ChosenRepository::new(pool_as("muselens_runtime").await);
    let (mac, pc) = (computer(&owner, "Mac").await, computer(&owner, "PC").await);
    let ids: Vec<i64> = sqlx::query_scalar(PROFILES)
        .fetch_all(&owner)
        .await
        .unwrap();
    let [a, b, c] = ids[..] else {
        panic!("{ids:?}")
    };

    assert_eq!(store.chosen(Some(mac)).await.unwrap().own, None);
    // Both ask for the same one at once, and one of them has it.
    let (first, second) = (change(&[a, b], &[]), change(&[b, c], &[]));
    let (one, other) = tokio::join!(store.choose(mac, &first), store.choose(pc, &second));
    let (one, other) = (one.unwrap(), other.unwrap());
    let refused = [&one.elsewhere, &other.elsewhere];
    assert_eq!(refused.iter().map(|some| some.len()).sum::<usize>(), 1);
    // In any case the Mac takes it now.
    let answer = store.choose(mac, &change(&[a, b], &[b])).await.unwrap();
    assert_eq!(own(&answer), (vec![(a, true), (b, true)], true, false));
    let answer = store.choose(pc, &second).await.unwrap();
    let elsewhere = &answer.elsewhere[..];
    assert_eq!((elsewhere[0].id, &*elsewhere[0].computer), (b, "Mac"));
    assert_eq!(answer.others[0].name, "Mac");
    assert_eq!(own(&answer).0, [(c, true)]);
    let unknown = store.choose(pc, &change(&[i64::MAX], &[])).await;
    assert_eq!(unknown.unwrap_err().kind, ErrorKind::NotFound);

    // The day came four days ago, and the server was there. A day later it was not.
    let ago = async |name: &str, field: &str, days: i64| {
        let set = "UPDATE library.settings SET document=jsonb_set(document,$2::text[],to_jsonb(floor(extract(epoch FROM clock_timestamp()))::bigint-86400*$3))
          WHERE category='chosen' AND name=$1";
        let path: Vec<&str> = field.split('.').collect();
        sqlx::query(set)
            .bind(name)
            .bind(path)
            .bind(days)
            .execute(&owner)
            .await
            .unwrap();
    };
    ago("plans", &format!("{mac}.due"), 4).await;
    // Nobody ever said that the server is there.
    assert!(!own(&store.chosen(Some(mac)).await.unwrap()).2);
    store.there().await.unwrap();
    ago("there", "since", 9).await;
    assert!(own(&store.chosen(Some(mac)).await.unwrap()).2);
    ago("there", "seen", 1).await;
    store.there().await.unwrap();
    assert!(!own(&store.chosen(Some(mac)).await.unwrap()).2);

    // Written while the clock was ahead, so it says nothing of this turn.
    let job: Uuid = sqlx::query_scalar(JOB)
        .bind(a)
        .fetch_one(&owner)
        .await
        .unwrap();
    let ends = async |at: &'static str| {
        sqlx::query(at).bind(job).execute(&owner).await.unwrap();
    };
    ends("UPDATE library.jobs SET finished_at=clock_timestamp()+interval '9 days' WHERE id=$1")
        .await;
    let now = store.chosen(Some(mac)).await.unwrap();
    assert_eq!(own(&now).0, [(a, true), (b, true)]);
    // A visit that left a post to the next one. The turn goes on for the rest of them.
    ends(LEFT).await;
    ends("UPDATE library.jobs SET finished_at=clock_timestamp() WHERE id=$1").await;
    let now = store.chosen(Some(mac)).await.unwrap();
    assert_eq!(own(&now).0, [(a, true), (b, true)]);
    // One is done by whichever computer, and the other cannot be had.
    ends("UPDATE library.job_posts SET job_state='accepted' WHERE job_id=$1").await;
    let now = store.chosen(Some(mac)).await.unwrap();
    assert_eq!(own(&now).0, [(a, false), (b, true)]);
    let passed = ChosenPassed {
        profile: b,
        due_at: now.own.unwrap().due_at,
    };
    for _ in 0..2 {
        let after = store.passed(mac, &passed).await.unwrap();
        assert_eq!(own(&after), (vec![(a, false), (b, false)], false, false));
        let own = after.own.unwrap();
        assert!(own.due_at > after.now && own.done_at.is_some());
    }

    // What is picked on one computer shows on the other, and says nothing of whose it is.
    let picks = |profiles: &[i64]| ChosenNow {
        profiles: profiles.to_vec(),
        begin: false,
    };
    let before = store.chosen(Some(pc)).await.unwrap();
    let answer = store.picked(mac, &picks(&[c, a, i64::MAX])).await.unwrap();
    assert!(answer.picked.is_empty(), "Its own are no news to it");
    let after = store.chosen(Some(pc)).await.unwrap();
    assert_eq!((&after.own, &after.others), (&before.own, &before.others));
    let [seen] = &after.picked[..] else {
        panic!("{:?}", after.picked)
    };
    assert_eq!(seen.name, "Mac");
    assert_eq!(seen.profiles, ["chosen.3", "chosen.1"]);
    ago("picks", &format!("{mac}.at"), 3).await;
    assert!(store.chosen(Some(pc)).await.unwrap().picked.is_empty());
    store.picked(mac, &picks(&[a])).await.unwrap();
    assert_eq!(store.chosen(Some(pc)).await.unwrap().picked.len(), 1);
    store.picked(mac, &picks(&[])).await.unwrap();
    assert!(store.chosen(Some(pc)).await.unwrap().picked.is_empty());

    // Both owners press at once. One of them has it, and nothing of the other's is changed.
    let begin = |profiles: &[i64]| ChosenNow {
        begin: true,
        ..picks(profiles)
    };
    let free: i64 = sqlx::query_scalar(ANOTHER).fetch_one(&owner).await.unwrap();
    let (on_mac, on_pc) = (begin(&[a, free]), begin(&[c, free]));
    let (one, other) = tokio::join!(store.picked(mac, &on_mac), store.picked(pc, &on_pc));
    let refused = [one.unwrap().elsewhere, other.unwrap().elsewhere].concat();
    let [refused] = &refused[..] else {
        panic!("{refused:?}")
    };
    assert_eq!((refused.id, refused.own, refused.set), (free, false, None));
    let shown = [mac, pc].map(|of| store.chosen(Some(of)));
    let [one, other] = shown.map(|asked| async { asked.await.unwrap().picked.len() });
    assert_eq!(one.await + other.await, 1);
    store.picked(mac, &picks(&[])).await.unwrap();
    store.picked(pc, &picks(&[])).await.unwrap();
    // What another has in a set cannot be picked either.
    let refused = store.picked(pc, &begin(&[a])).await.unwrap().elsewhere;
    assert_eq!((&*refused[0].computer, refused[0].set), ("Mac", Some(1)));

    // Two sets of two computers want it at once, and the first set of each stays as it is.
    let second = ChosenChange {
        set: Some(2),
        every: Every::Week,
        ..change(&[free], &[])
    };
    let (one, other) = tokio::join!(store.choose(mac, &second), store.choose(pc, &second));
    let (one, other) = (one.unwrap(), other.unwrap());
    assert_eq!(one.elsewhere.len() + other.elsewhere.len(), 1);
    assert_eq!(one.mine.len() + other.mine.len(), 3);
    let now = store.chosen(Some(mac)).await.unwrap();
    assert_eq!((now.sets, now.mine.len() + now.others.len()), (3, 3));
    assert_eq!(now.own.as_ref(), now.mine.first());
    assert_eq!(own(&now).0, [(a, false), (b, false)]);

    // What a computer had that was removed is free.
    sqlx::query(
        "UPDATE library.clients SET enabled=false,revoked_at=clock_timestamp() WHERE id=$1",
    )
    .bind(mac)
    .execute(&owner)
    .await
    .unwrap();
    let answer = store.choose(pc, &change(&[a, b, c], &[])).await.unwrap();
    assert!(answer.elsewhere.is_empty());
    let left = answer.others.iter().flat_map(|one| &one.profiles);
    assert!(left.into_iter().all(|one| one.id == free));
    given_away(&owner, &store, pc, free).await;
}
/// A computer that is gone for good leaves nothing behind that keeps the others waiting.
async fn given_away(owner: &PgPool, store: &ChosenRepository, pc: Uuid, profile: i64) {
    store.choose(pc, &change(&[], &[])).await.unwrap();
    let sold = computer(owner, "Sold").await;
    let set = ChosenChange {
        set: Some(3),
        every: Every::Month,
        ..change(&[profile], &[profile])
    };
    store.choose(sold, &set).await.unwrap();
    // Its app runs, and its set is changed from another one all the same. Of two changes that saw
    // the same the later one is refused.
    let there = |profiles: &[i64], was: &[i64]| ChosenChange {
        profiles: profiles.to_vec(),
        take: Vec::new(),
        computer: Some(sold),
        was: Some(ChosenBefore {
            profiles: was.to_vec(),
            every: Every::Month,
        }),
        ..set.clone()
    };
    let gone = store.choose(pc, &there(&[], &[profile])).await.unwrap();
    assert!(gone.anywhere && gone.others.iter().all(|one| one.computer != sold));
    let late = store.choose(pc, &there(&[profile], &[profile])).await;
    assert_eq!(late.unwrap_err().code, "set_changed");
    let before = store.choose(sold, &set).await.unwrap().mine[0].clone();
    let picks = ChosenNow {
        profiles: vec![profile],
        begin: false,
    };
    store.picked(sold, &picks).await.unwrap();
    let left = |take| ChosenLeft {
        computer: sold,
        set: 3,
        take,
    };
    // Only one that is away can be taken over as it is.
    let refused = store.left(pc, &left(true)).await.unwrap_err();
    assert_eq!(refused.code, "computer_there");
    let seen = async |ago: &str| {
        sqlx::query("UPDATE library.clients SET last_seen_at=clock_timestamp()-$2::text::interval WHERE id=$1")
            .bind(sold)
            .bind(ago)
            .execute(owner)
            .await
            .unwrap();
        let mut others = store.chosen(Some(pc)).await.unwrap().others;
        others.retain(|one| one.computer == sold);
        (others[0].away, others[0].silent)
    };
    assert_eq!(seen("1 minute").await, (false, false));
    assert_eq!(seen("11 minutes").await, (true, false));
    assert_eq!(seen("4 days").await, (true, true));
    for _ in 0..2 {
        let taken = store.left(pc, &left(true)).await.unwrap();
        let [one] = &taken.mine[..] else {
            panic!("{taken:?}")
        };
        assert_eq!(
            (one.set, one.every, &one.due_at),
            (1, Every::Month, &before.due_at)
        );
        assert!(taken.others.iter().all(|one| one.computer != sold));
    }
    // It is disconnected with a set again, which goes to the other one with it.
    let clients = AgentAdministrationRepository::new(pool_as("muselens_runtime").await);
    store
        .choose(
            sold,
            &ChosenChange {
                set: None,
                ..set.clone()
            },
        )
        .await
        .unwrap();
    let nobody = clients
        .revoke_agent(sold, Leaves::To(Uuid::nil()), "owner")
        .await;
    assert!(nobody.is_err());
    clients
        .revoke_agent(sold, Leaves::To(pc), "owner")
        .await
        .unwrap();
    let after = store.chosen(Some(pc)).await.unwrap();
    assert_eq!(
        after.mine.iter().map(|one| one.set).collect::<Vec<_>>(),
        [1]
    );
    assert_eq!(after.mine[0].profiles[0].id, profile);
    assert!(after.picked.iter().all(|one| one.computer != sold));
    clients
        .revoke_agent(pc, Leaves::Stay, "owner")
        .await
        .unwrap();
    assert!(
        store
            .chosen(None)
            .await
            .unwrap()
            .others
            .iter()
            .any(|one| one.computer == pc)
    );
    clients
        .revoke_agent(pc, Leaves::End, "owner")
        .await
        .unwrap();
    assert!(
        store
            .chosen(None)
            .await
            .unwrap()
            .others
            .iter()
            .all(|one| one.computer != pc)
    );
}
/// Three that no other suite has.
const PROFILES: &str = "INSERT INTO library.profiles(username,download_folder_name,enabled,created_at,updated_at)
 SELECT 'chosen.'||n,'chosen.'||n,true,now()::text,now()::text FROM generate_series(1,3) n RETURNING id::bigint";
/// It is in no set yet.
const ANOTHER: &str =
    "INSERT INTO library.profiles(username,download_folder_name,enabled,created_at,updated_at)
 VALUES('chosen.4','chosen.4',true,now()::text,now()::text) RETURNING id::bigint";
/// A collection from this profile that ended just now.
const JOB: &str = "WITH config AS (INSERT INTO library.settings(category,name,revision_no,document,created_by,created_at)
  VALUES('policy','chosen',1,'{}','fixture',clock_timestamp()) RETURNING id)
 INSERT INTO library.jobs(id,profile_id,job_type,config_revision_id,storage_location_key,profile_snapshot,
  config_overrides_snapshot,execution_contract,state,priority,not_before,requested_by,cancel_requested,created_at,started_at,finished_at)
 SELECT gen_random_uuid(),$1,'sync',config.id,'compact_fixture','{}','{}','fixture','succeeded',0,
  clock_timestamp(),'fixture',false,clock_timestamp(),clock_timestamp(),clock_timestamp() FROM config RETURNING id";
/// A post that this collection left to the next one.
const LEFT: &str = "WITH post AS (INSERT INTO library.posts(profile_id,shortcode,canonical_url,discovery_order,source,
  status,carousel_complete,force_rescan,attempts,discovered_at,last_seen_at,updated_at)
  SELECT profile_id,'ChosenLeft','https://www.instagram.com/p/ChosenLeft/',1,'fixture','discovered',false,false,0,'x','x','x'
  FROM library.jobs WHERE id=$1 RETURNING id)
 INSERT INTO library.job_posts(job_id,scan_id,post_id,discovery_position,discovery_disposition,frontier_member,
  job_state,date_action,carousel_complete,created_at,updated_at,membership_state)
 SELECT $1,1,post.id,1,'new',false,'deferred_limit','deferred_limit',false,clock_timestamp(),clock_timestamp(),'verified' FROM post";
