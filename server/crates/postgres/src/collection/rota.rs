//! The five profiles that the server draws for each computer. The rules are in
//! `muselens_core::collection::rota`. All of it is one record beside the chosen sets and under
//! their lock, taken after the lock of the claims, so that no two computers get the same profile
//! and no claim begins between the facts and the draw. What ended a turn is read from the jobs
//! and from the pace; the claim never writes this record and the pace never reads it.
use super::chosen::{LOCK, read, save, time};
use crate::{
    base::{expiry::BROWSER_LOCK, heard::HEARD_AT},
    database_error,
};
use muselens_core::{
    Error, Result,
    collection::{
        pace::Slice,
        rota::{FIVE, Facts, Five, Profile, Rota, RotaStore, Turn},
    },
    contracts::rota::{RotaAsk, RotaComputer, RotaNext, RotaProfile, RotaState, RotaTurn},
};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Its name among the records of the chosen profiles.
const NAME: &str = "rota";
const PROFILES: &str = include_str!("../../sql/compact/rota/profiles.sql");
const NAMES: &str = "SELECT id::bigint,username FROM library.profiles WHERE id=ANY($1)";
/// How far the computer that asks is until its long rest, as the pace keeps it.
const SLICE: &str = "SELECT document->'slices'->($1::uuid::text) FROM library.settings
 WHERE category='pace_together' AND name='all' AND active";

/// The record as it is stored, for whoever holds the lock of the chosen profiles.
pub(crate) async fn stored(db: &mut PgConnection) -> Result<Rota> {
    read(db, NAME).await
}

/// The computers that are connected, with their names and when each was heard of last.
async fn computers(db: &mut PgConnection) -> Result<BTreeMap<Uuid, (String, i64)>> {
    let sql = format!(
        "SELECT id,name,floor(extract(epoch FROM coalesce({HEARD_AT},computer.created_at)))::bigint AS heard
         FROM library.clients computer WHERE kind='desktop' AND enabled AND revoked_at IS NULL"
    );
    let rows = sqlx::query(&sql).fetch_all(db).await;
    let one = |row: sqlx::postgres::PgRow| (row.get("id"), (row.get("name"), row.get("heard")));
    Ok(rows.map_err(database_error)?.into_iter().map(one).collect())
}

/// What is there when `computer` asks, and the names for the answer.
async fn facts(
    db: &mut PgConnection,
    computer: Uuid,
    now: i64,
) -> Result<(Facts, BTreeMap<i64, String>)> {
    let mut facts = Facts {
        now,
        ..Facts::default()
    };
    let mut names = BTreeMap::new();
    let rows = sqlx::query(PROFILES).fetch_all(&mut *db).await;
    for row in rows.map_err(database_error)? {
        let id: i64 = row.get("id");
        let profile = Profile {
            ended: row.get("ended"),
            open: row.get("open"),
        };
        facts.profiles.insert(id, profile);
        names.insert(id, row.get("username"));
    }
    let heard = |(id, (_, heard)): (Uuid, (String, i64))| (id, heard.min(now));
    facts.computers = computers(db).await?.into_iter().map(heard).collect();
    let slice: Option<serde_json::Value> = sqlx::query_scalar(SLICE)
        .bind(computer)
        .fetch_optional(&mut *db)
        .await
        .map_err(database_error)?
        .flatten();
    let slice: Option<Slice> = slice.and_then(|slice| serde_json::from_value(slice).ok());
    facts.rest = slice.and_then(|slice| slice.rest_began());
    Ok((facts, names))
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
    let on: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM library.profiles WHERE enabled AND archived_at IS NULL AND deleted_at IS NULL",
    )
    .fetch_one(&mut *db)
    .await
    .map_err(database_error)?;
    let connected = computers(db).await?;
    // One that was removed is forgotten with the next question of any other.
    let of = |(id, one): (&Uuid, &Five)| {
        let (name, _) = connected.get(id)?;
        Some(RotaComputer {
            computer: *id,
            name: name.clone(),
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
        let mut db = self.pool.begin().await.map_err(database_error)?;
        let now = locked(&mut db).await?;
        let mut rota = stored(&mut db).await?;
        let mut answer = RotaNext {
            on: rota.on,
            now: time(now),
            turn: None,
            five: Vec::new(),
        };
        if !rota.on {
            return Ok(answer);
        }
        let (facts, names) = facts(&mut db, computer, now).await?;
        if !facts.computers.contains_key(&computer) {
            return Err(Error::not_found("Client does not exist."));
        }
        let step = rota.next(computer, ask.after.as_ref(), &facts, seed());
        save(&mut db, NAME, &rota, &computer.to_string()).await?;
        db.commit().await.map_err(database_error)?;
        let mine = &rota.computers[&computer];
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
                count = mine.turns,
                became = step.ended.map(|why| why.name()),
                stage = "rota",
                "A computer is at another profile, or has none now"
            );
        }
        answer.turn = mine.turn.as_ref().map(|at| turn(at, &names));
        answer.five = five(mine, &names);
        Ok(answer)
    }

    async fn state(&self) -> Result<RotaState> {
        let mut db = self.pool.begin().await.map_err(database_error)?;
        let now = crate::collection::pace::clock(&mut *db).await?;
        let rota = stored(&mut db).await?;
        state(&mut db, &rota, now).await
    }

    async fn switch(&self, on: bool, by: &str) -> Result<RotaState> {
        let mut db = self.pool.begin().await.map_err(database_error)?;
        let now = locked(&mut db).await?;
        let mut rota = stored(&mut db).await?;
        let changed = rota.switch(on, now);
        if changed {
            save(&mut db, NAME, &rota, by).await?;
        }
        let state = state(&mut db, &rota, now).await?;
        db.commit().await.map_err(database_error)?;
        if changed {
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
