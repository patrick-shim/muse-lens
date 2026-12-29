//! The phones that are notified, in rows of the settings: one for each, one for the key that
//! signs, and one for what was told.
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    computers::phone_alarms::{Browser, PhoneBook, Reachable, Told},
    contracts::phones::Phone,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// More than anybody has. The oldest are not removed for a new one.
const MOST: i64 = 20;
const KEY: &str = "key";
const TOLD: &str = "told";

const READ: &str =
    "SELECT document FROM library.settings WHERE category='phones' AND name=$1 AND active";
const PHONES: &str = "SELECT name,created_at,document FROM library.settings
 WHERE category='phones' AND name NOT IN('key','told') AND active ORDER BY created_at,id";
/// The first key stays, whoever comes at the same moment.
const FIRST: &str = "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,activated_at,activated_by,active)
 VALUES('phones',$1,1,1,$2,$3,clock_timestamp(),clock_timestamp(),$3,true) ON CONFLICT(category,name,revision_no) DO NOTHING";
const WRITE: &str = "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,activated_at,activated_by,active)
 VALUES('phones',$1,1,1,$2,$3,clock_timestamp(),clock_timestamp(),$3,true)
 ON CONFLICT(category,name,revision_no) DO UPDATE SET document=EXCLUDED.document,active=true,activated_at=EXCLUDED.activated_at,activated_by=EXCLUDED.activated_by";
/// Its address and its secret are of no use to anybody any more.
const REMOVE: &str = "UPDATE library.settings SET document='{}',active=false,activated_at=clock_timestamp(),activated_by=$2
 WHERE category='phones' AND name=$1 AND active";
const REACHED: &str = "UPDATE library.settings SET document=document||jsonb_build_object('failed',NOT $2)
  ||CASE WHEN $2 THEN jsonb_build_object('reached',floor(extract(epoch FROM clock_timestamp()))::bigint) ELSE '{}' END
 WHERE category='phones' AND name=$1 AND active";

#[derive(Serialize, Deserialize)]
struct Kept {
    name: String,
    browser: Browser,
    #[serde(default)]
    reached: Option<i64>,
    #[serde(default)]
    failed: bool,
}

#[derive(Clone)]
pub struct PhoneRepository {
    pool: PgPool,
}
impl PhoneRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    async fn read(&self, name: &str) -> Result<Option<Value>> {
        sqlx::query_scalar(READ)
            .bind(name)
            .fetch_optional(&self.pool)
            .await
            .map_err(crate::database_error)
    }
    async fn write(&self, how: &str, name: &str, document: Value, actor: &str) -> Result<()> {
        sqlx::query(how)
            .bind(name)
            .bind(document)
            .bind(actor)
            .execute(&self.pool)
            .await
            .map_err(crate::database_error)?;
        Ok(())
    }
}
#[async_trait]
impl PhoneBook for PhoneRepository {
    async fn signing_key(&self, fresh: &str) -> Result<String> {
        self.write(FIRST, KEY, json!(fresh), "server").await?;
        let kept = self.read(KEY).await?;
        kept.and_then(|key| key.as_str().map(str::to_owned))
            .ok_or_else(|| Error::conflict("The stored key of the notifications is invalid."))
    }
    async fn phones(&self) -> Result<Vec<Reachable>> {
        let rows: Vec<(String, DateTime<Utc>, Value)> = sqlx::query_as(PHONES)
            .fetch_all(&self.pool)
            .await
            .map_err(crate::database_error)?;
        // One that a newer server wrote in another way is not worth the others.
        Ok(rows
            .into_iter()
            .filter_map(|(id, added, document)| {
                let kept: Kept = serde_json::from_value(document).ok()?;
                let reached = kept.reached.and_then(|at| DateTime::from_timestamp(at, 0));
                Some(Reachable {
                    phone: Phone {
                        id: id.parse().ok()?,
                        name: kept.name,
                        added_at: added.into(),
                        reached_at: reached.map(Into::into),
                        failed: kept.failed,
                    },
                    browser: kept.browser,
                })
            })
            .collect())
    }
    async fn add(&self, id: Uuid, name: &str, browser: &Browser, actor: &str) -> Result<()> {
        let others: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM library.settings WHERE category='phones' AND name NOT IN('key','told',$1) AND active",
        )
        .bind(id.to_string())
        .fetch_one(&self.pool)
        .await
        .map_err(crate::database_error)?;
        if others >= MOST {
            return Err(Error::conflict("Too many phones are notified already."));
        }
        let kept = Kept {
            name: name.into(),
            browser: browser.clone(),
            reached: None,
            failed: false,
        };
        self.write(WRITE, &id.to_string(), json!(kept), actor).await
    }
    async fn remove(&self, id: Uuid, actor: &str) -> Result<bool> {
        let done = sqlx::query(REMOVE)
            .bind(id.to_string())
            .bind(actor)
            .execute(&self.pool)
            .await
            .map_err(crate::database_error)?;
        Ok(done.rows_affected() > 0)
    }
    async fn reached(&self, id: Uuid, taken: bool) -> Result<()> {
        sqlx::query(REACHED)
            .bind(id.to_string())
            .bind(taken)
            .execute(&self.pool)
            .await
            .map_err(crate::database_error)?;
        Ok(())
    }
    async fn told(&self) -> Result<Told> {
        let told = self.read(TOLD).await?;
        Ok(told
            .and_then(|told| serde_json::from_value(told).ok())
            .unwrap_or_default())
    }
    async fn keep(&self, told: &Told) -> Result<()> {
        self.write(WRITE, TOLD, json!(told), "server").await
    }
}
