//! The settings of the apps in the library. A change is a row of its own whose value never
//! changes: `all/theme` or `<computer>/theme`, its number, its value, its time and who made it.
//! It also holds the ids of the requests that asked for just that, as each counts once.
use muselens_core::{
    Error, Result,
    computers::app_settings::{self, AppSettingsStore, Place, Set, sorted},
    contracts::app_settings::{
        AppSettingChange, AppSettings, AppSettingsChange, SettingsOfComputers,
    },
};
use serde_json::Value;
use sqlx::{PgConnection, PgExecutor, PgPool, Postgres, Row, Transaction};
use std::collections::BTreeMap;
use uuid::Uuid;

/// One change after the other, so that two first changes of a setting get two numbers.
const LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended('muselens.app_settings',0))";
const NOW: &str = "SELECT split_part(name,'/',1) AS place,split_part(name,'/',2) AS name,document->'value' AS value
 FROM library.settings WHERE category='app' AND active";
const RETIRE: &str =
    "UPDATE library.settings SET active=false WHERE category='app' AND name=$1 AND active";
const ADD: &str = "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,activated_at,activated_by,active)
 SELECT 'app',$1,COALESCE(max(revision_no),0)+1,1,jsonb_build_object('value',$2::jsonb,'requests',jsonb_build_array($4::uuid)),$3,clock_timestamp(),clock_timestamp(),$3,true
 FROM library.settings WHERE category='app' AND name=$1";
/// Another request for the value that holds already.
const ALSO: &str = "UPDATE library.settings SET document=jsonb_set(document,'{requests}',document->'requests'||jsonb_build_array($2::uuid))
 WHERE category='app' AND name=$1 AND active";
/// Whether this very change was taken before.
const TAKEN: &str = "SELECT EXISTS(SELECT FROM library.settings WHERE category='app' AND name=$1 AND document->'requests' ? $2::uuid::text)";
const HISTORY: &str =
    "SELECT revision_no,document->'value' AS value,created_by,created_at FROM library.settings
 WHERE category='app' AND name=$1 ORDER BY revision_no DESC LIMIT 100";
/// One that was replaced stays while it has settings.
const COMPUTERS: &str = "SELECT c.id,c.name,c.enabled AND c.revoked_at IS NULL AS connected FROM library.clients c
 WHERE c.kind='desktop' AND ((c.enabled AND c.revoked_at IS NULL) OR EXISTS(
  SELECT FROM library.settings s WHERE s.category='app' AND s.active AND split_part(s.name,'/',1)=c.id::text))
 ORDER BY connected DESC,lower(c.name),c.id";

fn text(place: Place) -> String {
    match place {
        Place::All => "all".into(),
        Place::Computer(id) => id.to_string(),
    }
}

/// What is set now, by its place. A value of `None` was once set and then left to the next
/// place.
struct Now(BTreeMap<String, BTreeMap<String, Option<Value>>>);
impl Now {
    async fn read(from: impl PgExecutor<'_>) -> Result<Self> {
        let rows = sqlx::query(NOW)
            .fetch_all(from)
            .await
            .map_err(crate::database_error)?;
        let mut places = BTreeMap::<String, BTreeMap<_, _>>::new();
        for row in rows {
            let value: Option<Value> = row.get("value");
            places
                .entry(row.get("place"))
                .or_default()
                .insert(row.get("name"), value.filter(|value| !value.is_null()));
        }
        Ok(Self(places))
    }
    fn set(&self, place: Place) -> Set {
        let mut set = Set::new();
        for (name, value) in self.0.get(&text(place)).into_iter().flatten() {
            if let Some(value) = value {
                set.insert(name.clone(), value.clone());
            }
        }
        set
    }
    fn of(&self, computer: Uuid) -> AppSettings {
        let own = self.set(Place::Computer(computer));
        AppSettings {
            computer,
            settings: app_settings::effective(&self.set(Place::All), &own),
            refused: Vec::new(),
            secure: None,
        }
    }
    /// `None`: nothing was ever set here.
    fn at(&self, place: Place, name: &str) -> Option<&Option<Value>> {
        self.0.get(&text(place))?.get(name)
    }
}

/// Adds a change, unless it is there already.
async fn write(
    connection: &mut PgConnection,
    now: &Now,
    place: Place,
    name: &str,
    value: Option<&Value>,
    (request, actor): (Uuid, &str),
) -> Result<()> {
    let there = now.at(place, name);
    let same = there.map_or(value.is_none(), |there| there.as_ref() == value);
    let name = format!("{}/{name}", text(place));
    let taken: bool = sqlx::query_scalar(TAKEN)
        .bind(&name)
        .bind(request)
        .fetch_one(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    if taken {
        return Ok(());
    }
    if same {
        // It may come again when the value is another one.
        sqlx::query(ALSO)
            .bind(&name)
            .bind(request)
            .execute(connection)
            .await
            .map_err(crate::database_error)?;
        return Ok(());
    }
    sqlx::query(RETIRE)
        .bind(&name)
        .execute(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(ADD)
        .bind(&name)
        .bind(value.cloned().unwrap_or_default())
        .bind(actor)
        .bind(request)
        .execute(connection)
        .await
        .map_err(crate::database_error)?;
    Ok(())
}

#[derive(Clone)]
pub struct AppSettingsRepository {
    pool: PgPool,
}
impl AppSettingsRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    async fn begin(&self) -> Result<Transaction<'static, Postgres>> {
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        sqlx::query(LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        Ok(transaction)
    }
}

#[async_trait::async_trait]
impl AppSettingsStore for AppSettingsRepository {
    async fn of(&self, computer: Uuid) -> Result<AppSettings> {
        Ok(Now::read(&self.pool).await?.of(computer))
    }

    async fn sent(&self, computer: Uuid, change: &AppSettingsChange) -> Result<AppSettings> {
        let (wishes, refused) = sorted(&change.settings, |wish| wish.value.as_ref());
        let place = Place::Computer(computer);
        let mut transaction = self.begin().await?;
        let now = Now::read(&mut *transaction).await?;
        let held = now.of(computer).settings;
        let actor = computer.to_string();
        for (name, wish) in wishes {
            let value = wish.value.as_ref();
            let known = change.first
                && (now.at(place, name).is_some()
                    || held.get(name).map(|held| &held.value) == value);
            if !known {
                let by = (wish.request_id, actor.as_str());
                write(&mut transaction, &now, place, name, value, by).await?;
            }
        }
        let after = Now::read(&mut *transaction).await?.of(computer);
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(AppSettings { refused, ..after })
    }

    async fn overview(&self) -> Result<SettingsOfComputers> {
        let mut connection = self.pool.acquire().await.map_err(crate::database_error)?;
        let now = Now::read(&mut *connection).await?;
        let computers = sqlx::query(COMPUTERS)
            .fetch_all(&mut *connection)
            .await
            .map_err(crate::database_error)?
            .iter()
            .map(|row| {
                let id = row.get("id");
                let set = now.set(Place::Computer(id));
                (id, row.get("name"), row.get("connected"), set)
            })
            .collect();
        Ok(app_settings::overview(now.set(Place::All), computers))
    }

    async fn settle(&self, name: &str, value: &Value, actor: &str) -> Result<()> {
        // Every start asks, and almost none has something to write.
        if Now::read(&self.pool).await?.at(Place::All, name).is_some() {
            return Ok(());
        }
        let mut transaction = self.begin().await?;
        let now = Now::read(&mut *transaction).await?;
        if now.at(Place::All, name).is_none() {
            let by = (Uuid::new_v4(), actor);
            write(&mut transaction, &now, Place::All, name, Some(value), by).await?;
        }
        transaction.commit().await.map_err(crate::database_error)
    }

    async fn set(
        &self,
        place: Place,
        wishes: &BTreeMap<String, Option<Value>>,
        request: Uuid,
        actor: &str,
    ) -> Result<SettingsOfComputers> {
        let (wishes, refused) = sorted(wishes, Option::as_ref);
        if wishes.is_empty() || !refused.is_empty() {
            return Err(Error::invalid(
                "The change names no setting or one that is not good.",
            ));
        }
        let mut transaction = self.begin().await?;
        if let Place::Computer(id) = place {
            let known: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM library.clients WHERE kind='desktop' AND id=$1)",
            )
            .bind(id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
            if !known {
                return Err(Error::not_found("The library has no such computer."));
            }
        }
        let now = Now::read(&mut *transaction).await?;
        for (name, value) in wishes {
            let by = (request, actor);
            write(&mut transaction, &now, place, name, value.as_ref(), by).await?;
        }
        transaction.commit().await.map_err(crate::database_error)?;
        self.overview().await
    }

    async fn history(&self, place: Place, name: &str) -> Result<Vec<AppSettingChange>> {
        let rows = sqlx::query(HISTORY)
            .bind(format!("{}/{name}", text(place)))
            .fetch_all(&self.pool)
            .await
            .map_err(crate::database_error)?;
        Ok(rows
            .iter()
            .map(|row| AppSettingChange {
                number: row.get("revision_no"),
                value: row
                    .get::<Option<Value>, _>("value")
                    .filter(|value| !value.is_null()),
                by: row.get("created_by"),
                at: row
                    .get::<chrono::DateTime<chrono::Utc>, _>("created_at")
                    .into(),
            })
            .collect())
    }
}
