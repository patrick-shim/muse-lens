//! One row for each Instagram login, named by a digest that needs the server's secret. Its
//! lock puts the questions of all computers in order, and the database has the only clock.
//! A lost secret or row makes the login a new one, which starts slower.
use scrapper_core::{
    Error, Result,
    contracts::pace::{PaceAnswer, PaceAskRequest, PaceGoOnRequest, PaceSlowDownRequest},
    control,
    pace::{Allowance, LoginPace, Report, Wait, Wanted},
    security::derive_login_name,
};
use serde_json::Value;
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::BTreeMap;
use uuid::Uuid;

const FIND: &str =
    "SELECT document FROM library.settings WHERE category='pace' AND name=$1 AND active FOR UPDATE";
const CREATE: &str = "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,active)
 VALUES('pace',$1,1,1,$2,'pace',clock_timestamp(),true) ON CONFLICT DO NOTHING";
const SAVE: &str =
    "UPDATE library.settings SET document=$2 WHERE category='pace' AND name=$1 AND active";
/// Asked after the lock was won, so no later question has an earlier time.
const NOW: &str = "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint";

fn compact() -> Result<()> {
    Ok(())
}
fn read(document: Value) -> Result<LoginPace> {
    serde_json::from_value::<LoginPace>(document)
        .map_err(|_| Error::conflict("The stored pace of this login is invalid."))?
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
    async fn change(
        &self,
        login: &str,
        wanted: Wanted,
        decide: impl FnOnce(&mut LoginPace, i64) -> Allowance,
    ) -> Result<PaceAnswer> {
        compact()?;
        let name = derive_login_name(&self.key, login);
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query("SET LOCAL lock_timeout='5s'")
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let stored = match find(&mut transaction, &name).await? {
            Some(stored) => stored,
            None => {
                let new = LoginPace::new(now(&mut transaction).await?);
                sqlx::query(CREATE)
                    .bind(&name)
                    .bind(written(&new)?)
                    .execute(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
                // Another computer may have been first.
                find(&mut transaction, &name)
                    .await?
                    .ok_or_else(|| Error::unavailable("The pace of this login is unavailable."))?
            }
        };
        let mut pace = read(stored)?;
        let now = now(&mut transaction).await?;
        let allowance = decide(&mut pace, now);
        sqlx::query(SAVE)
            .bind(&name)
            .bind(written(&pace)?)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(PaceAnswer::new(allowance, wanted, now))
    }
}
fn written(pace: &LoginPace) -> Result<Value> {
    serde_json::to_value(pace).map_err(|_| Error::internal("The pace could not be encoded."))
}
async fn find(transaction: &mut Transaction<'_, Postgres>, name: &str) -> Result<Option<Value>> {
    sqlx::query_scalar(FIND)
        .bind(name)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(super::database_error)
}
async fn now(transaction: &mut Transaction<'_, Postgres>) -> Result<i64> {
    sqlx::query_scalar(NOW)
        .fetch_one(&mut **transaction)
        .await
        .map_err(super::database_error)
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
        self.change(&request.login, request.wants, |pace, now| {
            pace.ask(now, asked, request.wants, request.gentler, report)
        })
        .await
    }
    async fn slow_down(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceSlowDownRequest,
    ) -> Result<PaceAnswer> {
        let asked = (agent_id, request_id);
        self.change(&request.login, Wanted::Nothing, |pace, now| {
            let retry_after = request.retry_after_seconds;
            pace.slow_down(now, asked, request.round, retry_after, request.progress)
        })
        .await
    }
    async fn go_on(
        &self,
        agent_id: Uuid,
        request_id: Uuid,
        request: &PaceGoOnRequest,
    ) -> Result<PaceAnswer> {
        let asked = (agent_id, request_id);
        self.change(&request.login, Wanted::Nothing, |pace, now| {
            pace.go_on(now, asked, request.round)
        })
        .await
    }
}

/// For the progress screen: the computers that wait for the pace now, with the reason. Times
/// are seconds of the database's clock.
pub async fn waiting_computers(pool: &PgPool) -> Result<Vec<(Uuid, Wait)>> {
    compact()?;
    let now: i64 = sqlx::query_scalar(NOW)
        .fetch_one(pool)
        .await
        .map_err(super::database_error)?;
    let stored: Vec<Value> = sqlx::query_scalar(
        "SELECT document FROM library.settings WHERE category='pace' AND active ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .map_err(super::database_error)?;
    // One computer may be in the records of several logins. Its newest question counts.
    let mut newest = BTreeMap::new();
    for document in stored {
        // A record that cannot be read gives no permit. Here it must not hide the others.
        let Ok(pace) = read(document) else { continue };
        for (computer, asked_at, wait) in pace.asked(now) {
            if newest.get(&computer).is_none_or(|(at, _)| *at < asked_at) {
                newest.insert(computer, (asked_at, wait));
            }
        }
    }
    Ok(newest
        .into_iter()
        .filter_map(|(computer, (_, wait))| Some((computer, wait?)))
        .collect())
}
