//! One record for all Instagram logins of the owner. Its lock puts the questions of all
//! computers in order, and the database has the only clock.
//!
//! Up to build 203 each login was counted by itself, in a row named by a digest that needs the
//! server's secret. Such rows stay as copies, so that a server of before, if the owner goes back
//! to it, is no less strict. What it counted there is added when this one runs again.
use muselens_core::{
    Error, ErrorKind, Result,
    base::{hours::Hours, security::derive_login_name},
    collection::pace::{
        Allowance, Counted, Limited, LoginPace, Logins, LongLists, Report, Speed, Wait, Wanted,
    },
    contracts::{
        pace::{PaceAnswer, PaceAskRequest, PaceGoOnRequest, PaceSlowDownRequest},
        web::DevelopingChange,
    },
    services::control,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgConnection, PgExecutor, PgPool};
use std::collections::BTreeMap;
use uuid::Uuid;

/// For the time of one question.
const LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended('pace',4))";
const FIND: &str = "SELECT document FROM library.settings WHERE category='pace_together' AND name='all' AND active";
const SAVE: &str = "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,active)
 VALUES('pace_together','all',1,1,$1,'pace',clock_timestamp(),true)
 ON CONFLICT(category,name,revision_no) DO UPDATE SET document=EXCLUDED.document";
/// Every login with its lists, which an earlier server keeps in a record of their own, when one
/// of them is not a copy of the record of all. The clock may have been set back since, so only
/// what is written there can tell. The copies beside it hold a wait that the other one may not
/// know.
const APART: &str = "WITH logins AS (SELECT p.id,p.name,p.document,l.document AS lists,
  $1::jsonb IS NULL OR p.document IS DISTINCT FROM $1 OR l.document IS DISTINCT FROM $2 AS differs
  FROM library.settings p
  LEFT JOIN library.settings l ON l.category='pace_lists' AND l.name=p.name AND l.active
  WHERE p.category='pace' AND p.active)
 SELECT name,document,lists FROM logins WHERE EXISTS(SELECT FROM logins WHERE differs) ORDER BY id";
const COPY: &str = "WITH pace AS (INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,active)
  SELECT 'pace',name,1,1,$2,'pace',clock_timestamp(),true FROM (SELECT $1::text AS name
   UNION SELECT name FROM library.settings WHERE category='pace' AND active) logins
   WHERE name IS NOT NULL
  ON CONFLICT(category,name,revision_no) DO UPDATE SET document=EXCLUDED.document RETURNING name)
 INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,active)
 SELECT 'pace_lists',name,1,1,$3,'pace',clock_timestamp(),true FROM pace
 ON CONFLICT(category,name,revision_no) DO UPDATE SET document=EXCLUDED.document";
/// When posts were opened in the last day. The library does not know by which login, and one
/// that was opened and then put off may be here twice.
const POSTS_OPENED: &str = "SELECT floor(extract(epoch FROM at))::bigint FROM library.job_posts
 CROSS JOIN LATERAL (VALUES(inspected_at),(deferred_at)) t(at) WHERE at>clock_timestamp()-interval '25 hours'";
const SPEED: &str =
    "SELECT document FROM library.settings WHERE category='speed' AND name='collection' AND active";
const HOURS: &str =
    "SELECT document FROM library.settings WHERE category='speed' AND name='hours' AND active";
/// Whether this computer is at a profile that it collects from by itself.
const FOR_CHOSEN: &str =
    "SELECT EXISTS(SELECT FROM library.job_runs r JOIN library.jobs j ON j.id=r.job_id
  JOIN library.campaigns c ON c.id=j.campaign_id AND c.profile_username IS NOT NULL
  JOIN library.settings s ON s.category='chosen' AND s.name='plans' AND s.active
 WHERE r.agent_id=$1 AND r.state IN ('leased','running')
  AND EXISTS(SELECT FROM jsonb_path_query(s.document->($1::uuid::text),'$.**.profiles') one
   WHERE one @> to_jsonb(j.profile_id)))";
/// Since when the posts of a day are counted, after the owner let them begin anew.
const COUNTED: &str =
    "SELECT document FROM library.settings WHERE category='speed' AND name='counted' AND active";
const SAVE_SPEED: &str = "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,activated_at,activated_by,active)
 VALUES('speed',$3,1,1,$1,$2,clock_timestamp(),clock_timestamp(),$2,true)
 ON CONFLICT(category,name,revision_no) DO UPDATE SET document=EXCLUDED.document,
 activated_at=EXCLUDED.activated_at,activated_by=EXCLUDED.activated_by";
/// Asked after the lock was won, so no later question has an earlier time.
const NOW: &str = "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint";

fn read(document: Value) -> Result<LoginPace> {
    serde_json::from_value::<LoginPace>(document)
        .map_err(|_| Error::broken("The stored pace of this login is invalid."))?
        .checked()
}

#[derive(Clone)]
pub struct PaceRepository {
    pool: PgPool,
    key: Vec<u8>,
}
impl PaceRepository {
    pub fn new(pool: PgPool, key: Vec<u8>) -> Result<Self> {
        if key.len() < 32 {
            return Err(Error::invalid("The signing configuration is invalid."));
        }
        Ok(Self { pool, key })
    }
    /// `decide` gets what this login may still say about a round from before it was joined with
    /// the others, and takes it when that was said. With `ahead` the answer tells how far a list
    /// gets, for an app that is set to be gentler or not and may be about to begin a long one.
    async fn change(
        &self,
        login: &str,
        agent_id: Uuid,
        wanted: Wanted,
        ahead: Option<(bool, Option<i64>)>,
        decide: impl FnOnce(&mut LoginPace, i64, &mut Option<Before>) -> Allowance,
    ) -> Result<PaceAnswer> {
        let name = derive_login_name(&self.key, login);
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        begin_question(&mut transaction).await?;
        let now = clock(&mut *transaction).await?;
        let speed = speed(&mut *transaction).await?;
        let hours = hours(&mut *transaction).await?;
        let counted = counted_from(&mut *transaction).await?;
        let mut kept = kept(&mut transaction, now).await?;
        if kept.joined > 0 {
            tracing::info!(
                event = "paces_joined",
                count = kept.joined,
                "Logins that were counted apart are counted together"
            );
        }
        let asks_for_chosen: bool = sqlx::query_scalar(FOR_CHOSEN)
            .bind(agent_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let mut before = kept.rounds.remove(&name);
        let mut pace = kept
            .pace
            .with(speed, hours, kept.lists)
            .with_chosen(kept.chosen, asks_for_chosen, now)
            .counted_from(counted)
            .with_long_lists(kept.long_lists)
            .with_developing(kept.developing, now);
        let allowance = decide(&mut pace, now, &mut before);
        if let Some(before) = before {
            kept.rounds.insert(name.clone(), before);
        }
        let mut answer = PaceAnswer::new(allowance, wanted, now);
        if let Some((gentler, lists)) = ahead {
            answer = answer.with_lists_ahead(pace.tell_ahead(now, agent_id, gentler, lists));
        }
        kept.lists = pace.lists().clone();
        kept.chosen = pace.of_chosen().clone();
        kept.long_lists = pace.long_lists().clone();
        let ended = kept.developing.is_some() && pace.developing().is_none();
        kept.developing = pace.developing();
        kept.pace = pace;
        save(&mut transaction, Some(&name), &kept).await?;
        transaction.commit().await.map_err(crate::database_error)?;
        if ended {
            tracing::info!(
                event = "developing_ended",
                stage = "speed",
                "Developer mode is over, as its time ended or Instagram refused a request"
            );
        }
        Ok(answer)
    }
}

async fn begin_question(db: &mut PgConnection) -> Result<()> {
    for sql in ["SET LOCAL lock_timeout='5s'", LOCK] {
        sqlx::query(sql)
            .execute(&mut *db)
            .await
            .map_err(crate::database_error)?;
    }
    Ok(())
}
/// The record of all and the copy of each login, with the one that asked if it is new.
async fn save(db: &mut PgConnection, login: Option<&str>, kept: &Kept) -> Result<()> {
    sqlx::query(COPY)
        .bind(login)
        .bind(written(&kept.pace)?)
        .bind(written(&kept.lists)?)
        .execute(&mut *db)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(SAVE)
        .bind(written(kept)?)
        .execute(&mut *db)
        .await
        .map_err(crate::database_error)?;
    Ok(())
}
/// What is stored under the lock.
#[derive(Serialize, Deserialize)]
struct Kept {
    pace: LoginPace,
    lists: Counted,
    /// The posts of `pace` that were opened for chosen profiles.
    #[serde(default)]
    chosen: Counted,
    /// An earlier server leaves them out, and then nobody hears of them for a while.
    #[serde(default)]
    long_lists: LongLists,
    /// Until when the owner develops. An earlier server leaves it out, and then it is over.
    #[serde(default)]
    developing: Option<i64>,
    /// Of each login whose round was a lower one when it was joined with the others.
    #[serde(default)]
    rounds: BTreeMap<String, Before>,
    /// So many logins were counted apart until now.
    #[serde(skip)]
    joined: usize,
}
/// Its app names a round from `own` up to `joined` only for a 429 that it met before it could
/// hear of the new count. The first one counts.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct Before {
    own: i64,
    joined: i64,
}
/// The pace now, also before anything was asked since the logins were counted apart.
async fn kept(db: &mut PgConnection, now: i64) -> Result<Kept> {
    let bad = || Error::broken("The stored pace is invalid.");
    let stored: Option<Value> = sqlx::query_scalar(FIND)
        .fetch_optional(&mut *db)
        .await
        .map_err(crate::database_error)?;
    let apart: Vec<(String, Value, Option<Value>)> = sqlx::query_as(APART)
        .bind(stored.as_ref().map(|stored| &stored["pace"]))
        .bind(stored.as_ref().map(|stored| &stored["lists"]))
        .fetch_all(&mut *db)
        .await
        .map_err(crate::database_error)?;
    let kept: Option<Kept> = stored
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| bad())?;
    let mut own = Vec::new();
    let mut others = Vec::new();
    for (name, document, lists) in apart {
        let pace = read(document)?;
        if pace.is_old(now) {
            continue;
        }
        own.push((name, pace.round()));
        // Without the record this login was last used with a server up to 0.00.14.
        let mixed = lists.is_none();
        let pace = pace.with(Speed::default(), Hours::off(), read_lists(lists)?);
        others.push(if mixed {
            let opened = sqlx::query_scalar(POSTS_OPENED)
                .fetch_all(&mut *db)
                .await
                .map_err(crate::database_error)?;
            pace.with_lists_apart(opened)
        } else {
            pace
        });
    }
    let joined = others.len();
    let (base, chosen, long_lists, developing, mut rounds) = match kept {
        Some(Kept {
            pace,
            lists,
            chosen,
            long_lists,
            developing,
            rounds,
            ..
        }) => {
            let pace = pace.checked()?;
            (
                Some(pace.with(Speed::default(), Hours::off(), lists)),
                chosen,
                long_lists,
                developing,
                rounds,
            )
        }
        None => (
            None,
            Counted::new(),
            LongLists::new(),
            None,
            BTreeMap::new(),
        ),
    };
    let pace = LoginPace::together(base, others, now).unwrap_or_else(|| LoginPace::new(now));
    for (name, own) in own.into_iter().filter(|(_, own)| *own < pace.round()) {
        let joined = pace.round();
        let known = rounds.entry(name).or_insert(Before { own, joined });
        *known = Before {
            own: own.min(known.own),
            joined,
        };
    }
    Ok(Kept {
        lists: pace.lists().clone(),
        pace,
        chosen,
        long_lists,
        developing,
        rounds,
        joined,
    })
}
fn written(pace: &impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(pace).map_err(|_| Error::internal("The pace could not be encoded."))
}
fn read_lists(document: Option<Value>) -> Result<Counted> {
    document.map_or_else(
        || Ok(Counted::new()),
        |document| {
            serde_json::from_value::<Counted>(document)
                .ok()
                .filter(|lists| lists.iter().all(|(_, count)| *count > 0))
                .ok_or_else(|| Error::broken("The stored pace of this login is invalid."))
        },
    )
}
/// The owner's choice, or [`Speed::default`].
pub(crate) async fn speed(from: impl PgExecutor<'_>) -> Result<Speed> {
    let stored: Option<Value> = sqlx::query_scalar(SPEED)
        .fetch_optional(from)
        .await
        .map_err(crate::database_error)?;
    // Only a newer server knows more of them.
    let named = |name: &str| {
        let document = stored.as_ref()?;
        serde_json::from_value::<Speed>(document[name].clone()).ok()
    };
    Ok(named("stage")
        .or_else(|| named("speed").map(Speed::from_before))
        .unwrap_or_default())
}
/// For a new server. One whose owner chose nothing keeps what [`Speed::default`] says.
pub async fn begin_with(pool: &PgPool, speed: Speed, actor: &str) -> Result<()> {
    save_speed(pool, speed, actor).await
}
pub(crate) async fn save_speed(pool: &PgPool, speed: Speed, actor: &str) -> Result<()> {
    sqlx::query(SAVE_SPEED)
        .bind(serde_json::json!({ "stage": speed, "speed": speed.for_before() }))
        .bind(actor)
        .bind("collection")
        .execute(pool)
        .await
        .map_err(crate::database_error)?;
    tracing::info!(event="speed_chosen",detail=?speed,stage="speed","The owner chose how fast to collect");
    Ok(())
}
/// The owner's hours. They do not count before the owner turned them on.
pub(crate) async fn hours(from: impl PgExecutor<'_>) -> Result<Hours> {
    let stored: Option<Value> = sqlx::query_scalar(HOURS)
        .fetch_optional(from)
        .await
        .map_err(crate::database_error)?;
    Ok(stored
        .and_then(|document| {
            serde_json::from_value::<Hours>(document)
                .ok()?
                .checked()
                .ok()
        })
        .unwrap_or_else(Hours::off))
}
pub(crate) async fn save_hours(to: impl PgExecutor<'_>, hours: &Hours, actor: &str) -> Result<()> {
    sqlx::query(SAVE_SPEED)
        .bind(written(hours)?)
        .bind(actor)
        .bind("hours")
        .execute(to)
        .await
        .map_err(crate::database_error)?;
    tracing::info!(event="hours_chosen",detail=?hours,stage="speed","The owner chose in which hours to collect");
    Ok(())
}
async fn counted_from(from: impl PgExecutor<'_>) -> Result<Option<i64>> {
    let stored: Option<Value> = sqlx::query_scalar(COUNTED)
        .fetch_optional(from)
        .await
        .map_err(crate::database_error)?;
    Ok(stored.and_then(|document| document["from"].as_i64()))
}
/// The day begins anew. The counts of an hour, a wait and the slow factor stay as they are.
pub(crate) async fn count_anew(pool: &PgPool, actor: &str) -> Result<()> {
    sqlx::query(SAVE_SPEED)
        .bind(serde_json::json!({ "from": clock(pool).await? }))
        .bind(actor)
        .bind("counted")
        .execute(pool)
        .await
        .map_err(crate::database_error)?;
    tracing::info!(
        event = "count_anew",
        stage = "speed",
        "The owner let the posts of a day be counted anew"
    );
    Ok(())
}
/// Take back what a 429 left of the limits. The copies of each login are written too, or they
/// would count as what an earlier server did, and slow down everything again.
pub(crate) async fn lift_slowdown(pool: &PgPool) -> Result<()> {
    let mut transaction = pool.begin().await.map_err(crate::database_error)?;
    begin_question(&mut transaction).await?;
    let now = clock(&mut *transaction).await?;
    let mut kept = kept(&mut transaction, now).await?;
    if !kept.pace.lift_slowdown() {
        return Ok(());
    }
    save(&mut transaction, None, &kept).await?;
    transaction.commit().await.map_err(crate::database_error)?;
    tracing::info!(
        event = "slowdown_lifted",
        stage = "speed",
        "The owner took back the lower limits of an earlier refusal"
    );
    Ok(())
}
/// Begin or end developer mode, for all computers from their next question on.
pub(crate) async fn develop(pool: &PgPool, change: DevelopingChange) -> Result<()> {
    let mut transaction = pool.begin().await.map_err(crate::database_error)?;
    begin_question(&mut transaction).await?;
    let now = clock(&mut *transaction).await?;
    let mut kept = kept(&mut transaction, now).await?;
    let event = match change {
        DevelopingChange::Begin => {
            kept.pace.develop(now)?;
            "developing_begun"
        }
        DevelopingChange::End if kept.developing.is_none() => return Ok(()),
        DevelopingChange::End => {
            kept.pace.end_developing();
            "developing_ended_by_hand"
        }
    };
    kept.developing = kept.pace.developing();
    save(&mut transaction, None, &kept).await?;
    transaction.commit().await.map_err(crate::database_error)?;
    tracing::info!(
        event,
        stage = "speed",
        "The owner turned developer mode on or off"
    );
    Ok(())
}
/// Seconds of the database's clock.
pub(crate) async fn clock(from: impl PgExecutor<'_>) -> Result<i64> {
    sqlx::query_scalar(NOW)
        .fetch_one(from)
        .await
        .map_err(crate::database_error)
}
/// What is left of a number for a whole day while Instagram is asked more gently.
pub(crate) async fn lowered(db: &mut PgConnection, whole: i64) -> Result<i64> {
    let (speed, hours) = (speed(&mut *db).await?, hours(&mut *db).await?);
    let now = clock(&mut *db).await?;
    let logins = logins(db, speed, hours, now).await?;
    Ok(logins
        .lowered
        .map_or(whole, |lowered| lowered.share(whole, speed)))
}
/// For whoever only looks. A record that cannot be read gives no permit, but it must not hide
/// everything else on the screen.
async fn shown(db: &mut PgConnection, now: i64) -> Result<Option<Kept>> {
    match kept(db, now).await {
        Err(error) if error.kind == ErrorKind::Conflict => Ok(None),
        kept => kept.map(Some),
    }
}
/// What the logins did in the last day, and what holds for them.
pub(crate) async fn logins(
    db: &mut PgConnection,
    speed: Speed,
    hours: Hours,
    now: i64,
) -> Result<Logins> {
    let kept = shown(db, now).await?;
    let counted = counted_from(&mut *db).await?;
    let pace = kept.map(|kept| {
        let pace = kept.pace.with(speed, hours, kept.lists);
        pace.counted_from(counted)
            .with_developing(kept.developing, now)
    });
    Ok(Logins::new(pace, now))
}

#[async_trait::async_trait]
impl control::Pace for PaceRepository {
    async fn ask(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceAskRequest,
    ) -> Result<PaceAnswer> {
        let report = Report {
            by_hand: request.by_hand,
            requests: request.requests,
            sign: request.sign_since_change,
            progress: request.progress_since_round,
        };
        let asked = (agent_id, request_id);
        let ahead =
            (request.wants == Wanted::Nothing).then_some((request.gentler, request.long_list));
        self.change(
            &request.login,
            agent_id,
            request.wants,
            ahead,
            |pace, now, _| pace.ask(now, asked, request.wants, request.gentler, report),
        )
        .await
    }
    async fn slow_down(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceSlowDownRequest,
    ) -> Result<PaceAnswer> {
        let asked = (agent_id, request_id);
        self.change(
            &request.login,
            agent_id,
            Wanted::Nothing,
            None,
            |pace, now, before| {
                let retry_after = request.retry_after_seconds;
                let told = |b: &mut Before| (b.own..b.joined).contains(&request.round);
                let round = before.take_if(told).map_or(request.round, |_| pace.round());
                pace.slow_down(now, asked, round, retry_after, request.progress)
            },
        )
        .await
    }
    async fn go_on(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceGoOnRequest,
    ) -> Result<PaceAnswer> {
        let asked = (agent_id, request_id);
        self.change(
            &request.login,
            agent_id,
            Wanted::Nothing,
            None,
            |pace, now, _| pace.go_on(now, asked, request.round),
        )
        .await
    }
}

/// For the progress screen: the computers that wait for the pace now, with the reason. Times
/// are seconds of the database's clock.
pub async fn waiting_computers(pool: &PgPool) -> Result<Vec<(Uuid, (Wait, Option<Limited>))>> {
    let mut db = pool.acquire().await.map_err(crate::database_error)?;
    let now = clock(&mut *db).await?;
    let (speed, hours) = (speed(&mut *db).await?, hours(&mut *db).await?);
    let Some(kept) = shown(&mut db, now).await? else {
        return Ok(Vec::new());
    };
    let pace = kept.pace.with(speed, hours, Counted::new());
    Ok(pace
        .asked(now)
        .filter_map(|(computer, _, wait)| {
            let wait = wait?;
            Some((computer, (wait, pace.limited(&wait, now))))
        })
        .collect())
}
