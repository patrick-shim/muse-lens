//! The five profiles that the server draws for each computer. The rules are in
//! `muselens_core::collection::rota`. All of it is one record beside the chosen sets and under
//! their lock, taken after the lock of the claims, so that no two computers get the same profile
//! and no claim begins between the facts and the draw. What ended a turn is read from the jobs
//! and from the pace; the claim never writes this record and the pace never reads it.
use super::chosen::{LOCK, read, save, time};
use crate::{base::expiry::BROWSER_LOCK, database_error};
use muselens_core::{
    Error, Result,
    collection::{
        chosen::Picks,
        pace::Slice,
        rota::{AGAIN, Ended, FIVE, Facts, Five, Rota, RotaStore, Turn, Work},
    },
    contracts::rota::{
        RotaAsk, RotaComputer, RotaNext, RotaOpen, RotaProfile, RotaState, RotaTurn,
    },
};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Its name among the records of the chosen profiles.
const NAME: &str = "rota";
/// The profiles that an app can choose, as `ELIGIBLE` in `profiles/directory` lists them.
const POOL: &str = "SELECT id::bigint,username FROM library.profiles
 WHERE settings_updated_at IS NOT NULL AND enabled AND archived_at IS NULL AND deleted_at IS NULL
 AND length(btrim(download_folder_name))>0";
const BEGUN: &str = include_str!("../../sql/compact/rota/begun.sql");
const ENDED: &str = include_str!("../../sql/compact/rota/ended.sql");
const OPEN: &str = include_str!("../../sql/compact/rota/open.sql");
const NAMES: &str = "SELECT id::bigint,username FROM library.profiles WHERE id=ANY($1)";
pub(crate) const COMPUTERS: &str = "SELECT id,name FROM library.clients
 WHERE kind='desktop' AND enabled AND revoked_at IS NULL";
/// How far the computer that asks is until its long rest, as the pace keeps it.
const SLICE: &str = "SELECT document->'slices'->($1::uuid::text) FROM library.settings
 WHERE category='pace_together' AND name='all' AND active";

/// The record as it is stored. Nothing: what is stored cannot be read.
async fn stored(db: &mut PgConnection) -> Result<Option<Rota>> {
    let stored: serde_json::Value = read(db, NAME).await?;
    if stored.is_null() {
        return Ok(Some(Rota::default()));
    }
    Ok(serde_json::from_value(stored).ok())
}
/// The record for the sets and the claims, which go on without it: one that cannot be read
/// counts as off for them.
pub(crate) async fn or_off(db: &mut PgConnection) -> Result<Rota> {
    let stored = stored(db).await?;
    if stored.is_none() {
        unreadable();
    }
    Ok(stored.unwrap_or_default())
}
fn unreadable() {
    tracing::error!(
        event = "rota_unreadable",
        stage = "rota",
        "The record of the drawn profiles cannot be read, so nothing is drawn"
    );
}

/// The computers that are connected, with their names.
async fn computers(db: &mut PgConnection) -> Result<BTreeMap<Uuid, String>> {
    let rows = sqlx::query(COMPUTERS).fetch_all(db).await;
    let one = |row: sqlx::postgres::PgRow| (row.get("id"), row.get("name"));
    Ok(rows.map_err(database_error)?.into_iter().map(one).collect())
}

/// What is there when `computer` asks.
struct Known {
    facts: Facts,
    names: BTreeMap<i64, String>,
    /// The end of the long rest of that computer, while it rests.
    rests: Option<i64>,
}
impl Known {
    /// Nothing of the jobs that ended is read but of the few profiles that `mine` has or had
    /// last, so a question costs the same with many jobs as with few.
    async fn read(db: &mut PgConnection, computer: Uuid, now: i64, rota: &Rota) -> Result<Self> {
        let mut facts = Facts {
            now,
            ..Facts::default()
        };
        let mut names = BTreeMap::new();
        let rows = sqlx::query(POOL).fetch_all(&mut *db).await;
        for row in rows.map_err(database_error)? {
            let id: i64 = row.get("id");
            facts.profiles.insert(id, None);
            names.insert(id, row.get("username"));
        }
        let rows = sqlx::query(BEGUN).fetch_all(&mut *db).await;
        for row in rows.map_err(database_error)? {
            let work = Work {
                computer: row.get("computer"),
                worked: row.get::<i64, _>("worked").min(now),
            };
            if let Some(known) = facts.profiles.get_mut(&row.get::<i64, _>("profile")) {
                *known = Some(work);
            }
        }
        facts.computers = computers(db).await?.into_keys().collect();
        let mut picks: Picks = read(db, "picks").await?;
        picks.settle(now);
        let others = picks.0.iter().filter(|(id, pick)| {
            **id != computer && facts.computers.contains(id) && !pick.silent(now)
        });
        facts.picked = others.flat_map(|(_, pick)| pick.profiles.clone()).collect();
        if let Some(mine) = rota.computers.get(&computer) {
            let ids: BTreeSet<i64> = mine.profiles.iter().chain(&mine.last).copied().collect();
            let since = mine.turn.as_ref().map_or(now, |turn| turn.since);
            let rows = sqlx::query(ENDED)
                .bind(ids.into_iter().collect::<Vec<_>>())
                .bind(computer)
                .bind((since.min(now) - 60) as f64)
                .fetch_all(&mut *db)
                .await;
            for row in rows.map_err(database_error)? {
                let ended = Ended {
                    job: row.get("job"),
                    worked: row.get::<i64, _>("worked").min(now),
                    nothing: row.get("nothing"),
                };
                facts.ended.insert(row.get("profile"), ended);
            }
        }
        let slice: Option<serde_json::Value> = sqlx::query_scalar(SLICE)
            .bind(computer)
            .fetch_optional(&mut *db)
            .await
            .map_err(database_error)?
            .flatten();
        let slice: Option<Slice> = slice.and_then(|slice| serde_json::from_value(slice).ok());
        facts.rest = slice.as_ref().and_then(Slice::rest_began);
        Ok(Self {
            facts,
            names,
            rests: slice.and_then(|slice| slice.rests_until(now)),
        })
    }
}

fn five(five: &Five, names: &BTreeMap<i64, String>) -> Vec<RotaProfile> {
    let one = |id: &i64| RotaProfile {
        id: *id,
        username: names.get(id).cloned().unwrap_or_default(),
        had: five.had.contains(id),
    };
    five.profiles.iter().map(one).collect()
}
fn turn(turn: &Turn, names: &BTreeMap<i64, String>) -> RotaTurn {
    RotaTurn {
        number: turn.number,
        profile: turn.profile,
        username: names.get(&turn.profile).cloned().unwrap_or_default(),
        since: time(turn.since),
    }
}

/// A number that nobody can foresee.
fn seed() -> u64 {
    let (high, low) = Uuid::new_v4().as_u64_pair();
    high ^ low
}

async fn locked(db: &mut Transaction<'_, Postgres>) -> Result<i64> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(BROWSER_LOCK)
        .execute(&mut **db)
        .await
        .map_err(database_error)?;
    sqlx::query(LOCK)
        .execute(&mut **db)
        .await
        .map_err(database_error)?;
    crate::collection::pace::clock(&mut **db).await
}

async fn state(db: &mut PgConnection, rota: &Rota, now: i64) -> Result<RotaState> {
    let fives = rota.computers.values();
    let ids: BTreeSet<i64> = fives
        .flat_map(|five| five.profiles.iter().chain(&five.last))
        .copied()
        .collect();
    let rows = sqlx::query(NAMES)
        .bind(ids.into_iter().collect::<Vec<_>>())
        .fetch_all(&mut *db)
        .await;
    let named = |row: sqlx::postgres::PgRow| (row.get(0), row.get(1));
    let names: BTreeMap<i64, String> = rows
        .map_err(database_error)?
        .into_iter()
        .map(named)
        .collect();
    let on: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM ({POOL}) profiles"))
        .fetch_one(&mut *db)
        .await
        .map_err(database_error)?;
    let connected = computers(db).await?;
    // One that was removed is forgotten with the next question of any other.
    let of = |(id, one): (&Uuid, &Five)| {
        Some(RotaComputer {
            computer: *id,
            name: connected.get(id)?.clone(),
            asked: time(one.asked),
            silent: one.silent(now),
            turn: one.turn.as_ref().map(|at| turn(at, &names)),
            five: five(one, &names),
            last: one
                .last
                .iter()
                .filter_map(|id| names.get(id))
                .cloned()
                .collect(),
        })
    };
    Ok(RotaState {
        on: rota.on,
        since: (rota.since > 0).then(|| time(rota.since)),
        now: time(now),
        most: FIVE,
        profiles: usize::try_from(on).unwrap_or_default(),
        computers: rota.computers.iter().filter_map(of).collect(),
        unreadable: false,
    })
}

#[derive(Clone)]
pub struct RotaRepository {
    pool: PgPool,
}
impl RotaRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait::async_trait]
impl RotaStore for RotaRepository {
    async fn next(&self, computer: Uuid, ask: &RotaAsk) -> Result<RotaNext> {
        let off = |now: i64| RotaNext {
            on: false,
            now: time(now),
            turn: None,
            five: Vec::new(),
            ended: None,
            again_at: None,
            rests_until: None,
            open: None,
        };
        // While it is off a question waits for nobody: the locks are taken only when it is on.
        let mut db = self.pool.acquire().await.map_err(database_error)?;
        if !stored(&mut db).await?.is_some_and(|rota| rota.on) {
            return Ok(off(crate::collection::pace::clock(&mut *db).await?));
        }
        drop(db);
        let mut db = self.pool.begin().await.map_err(database_error)?;
        let now = locked(&mut db).await?;
        let Some(mut rota) = stored(&mut db).await?.filter(|rota| rota.on) else {
            return Ok(off(now));
        };
        let known = Known::read(&mut db, computer, now, &rota).await?;
        if !known.facts.computers.contains(&computer) {
            return Err(Error::not_found("Client does not exist."));
        }
        let step = rota.next(computer, ask.after.as_ref(), &known.facts, seed());
        save(&mut db, NAME, &rota, &computer.to_string()).await?;
        let mine = &rota.computers[&computer];
        let mut open = None;
        if let Some(turn) = &mine.turn {
            let row = sqlx::query(OPEN)
                .bind(turn.profile)
                .bind(computer)
                .fetch_optional(&mut *db)
                .await;
            open = row.map_err(database_error)?.map(|row| RotaOpen {
                campaign: row.get("campaign"),
                job: row.get("job"),
            });
        }
        db.commit().await.map_err(database_error)?;
        // A computer for which nothing is free asks again and again.
        if let Some(count) = step.drawn.filter(|count| *count > 0) {
            tracing::info!(
                event = "rota_drawn",
                computer_id = %computer,
                count,
                stage = "rota",
                "The next profiles were drawn for a computer"
            );
        }
        if step.ended.is_some() || step.began {
            tracing::info!(
                event = "rota_turn",
                computer_id = %computer,
                profile_id = mine.turn.as_ref().map(|turn| turn.profile),
                count = mine.turn.as_ref().map(|turn| turn.number),
                became = step.ended.map(|why| why.name()),
                stage = "rota",
                "A computer is at another profile, or has none now"
            );
        }
        Ok(RotaNext {
            on: true,
            now: time(now),
            turn: mine.turn.as_ref().map(|at| turn(at, &known.names)),
            five: five(mine, &known.names),
            ended: mine.before,
            again_at: mine.turn.is_none().then(|| time(now + AGAIN)),
            rests_until: known.rests.map(time),
            open,
        })
    }

    async fn state(&self) -> Result<RotaState> {
        let mut db = self.pool.begin().await.map_err(database_error)?;
        let now = crate::collection::pace::clock(&mut *db).await?;
        let rota = stored(&mut db).await?;
        let mut state = state(&mut db, &rota.clone().unwrap_or_default(), now).await?;
        state.unreadable = rota.is_none();
        Ok(state)
    }

    /// A record that cannot be read is begun anew by this: the owner was told of it, and there
    /// is no other way out.
    async fn switch(&self, on: bool, by: &str) -> Result<RotaState> {
        let mut db = self.pool.begin().await.map_err(database_error)?;
        let now = locked(&mut db).await?;
        let read = stored(&mut db).await?;
        let anew = read.is_none();
        let mut rota = read.unwrap_or_default();
        let changed = rota.switch(on, now);
        if changed || anew {
            save(&mut db, NAME, &rota, by).await?;
        }
        let state = state(&mut db, &rota, now).await?;
        db.commit().await.map_err(database_error)?;
        if anew {
            unreadable();
        }
        if changed || anew {
            tracing::info!(
                event = "rota_switched",
                on,
                stage = "rota",
                "Drawing profiles for the computers was turned on or off"
            );
        }
        Ok(state)
    }
}
