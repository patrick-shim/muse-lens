//! Computers that ask to be connected, and those that are. The rules are in
//! `sql/compact/connections.sql`.
use crate::{
    base::{
        audit::{AuditEvent, record},
        heard::HEARD_AT,
    },
    collection::chosen,
    computers::agents::{ends_before, known_machine, lock_work},
    database_error, rule_error,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    computers::connecting::{
        ComputerDesk, ConnectionDesk, before_under, request_ended, six_digits,
    },
    computers::{
        numbers::Numbers,
        server_identity::{ComputerKeys, hash_of},
    },
    contracts::computers::{
        ConnectedComputer, ConnectionAsk, ConnectionReply, ConnectionState, KnownComputer,
        WaitingComputer,
    },
    names::computer_names::shown_name,
};
use serde_json::json;
use sqlx::{PgPool, Row, postgres::PgRow};
use uuid::Uuid;

const WAITING: &str = "SELECT id,token_sha256,name,os_name,app_version,capabilities,created_at,expires_at FROM library.clients
 WHERE kind='enrollment' AND protocol_version IS NOT NULL AND revoked_at IS NULL AND expires_at>statement_timestamp()
 ORDER BY created_at,id";
/// Its ten minutes are over now, and it goes like any other that ended. Only one that still
/// asks: the owner may accept it at this very moment.
const WITHDRAW: &str = "UPDATE library.clients SET expires_at=clock_timestamp()
 WHERE id=$1 AND token_sha256=$2 AND kind='enrollment' AND protocol_version IS NOT NULL
  AND revoked_at IS NULL AND expires_at>clock_timestamp()";
const ACCEPTED_AS: &str = "SELECT client_id FROM library.clients WHERE kind='credential' AND id=$1";
const ASKED: &str = "SELECT name,capabilities,created_at FROM library.clients WHERE id=$1 AND kind='enrollment' AND protocol_version IS NOT NULL";
const NUMBERS: &str = "SELECT capabilities FROM library.clients WHERE id=$1 AND token_sha256=$2 AND kind='enrollment'";
/// Its first answer. What an accepted one collects by now goes on when somebody presses twice.
const IS_WAITING: &str =
    "SELECT EXISTS(SELECT FROM library.clients WHERE id=$1 AND kind='enrollment'
 AND protocol_version IS NOT NULL AND revoked_at IS NULL AND expires_at>clock_timestamp())";
/// As it is called now, unless another one has that name. Then it keeps its own.
const RENAME: &str = "UPDATE library.clients SET name=$2 WHERE id=$1 AND kind='desktop'
 AND NOT EXISTS(SELECT FROM library.clients other WHERE other.kind='desktop' AND other.id<>$1
  AND library.portable_key(other.name)=library.portable_key($2))";
/// The keys that open something now, as `LOOKUP` of the agents has it.
const KEYS: &str = "SELECT key.token_sha256 FROM library.clients key
 JOIN library.clients computer ON computer.id=key.client_id
 WHERE key.kind='credential' AND key.client_id=$1 AND key.revoked_at IS NULL
  AND (key.expires_at IS NULL OR key.expires_at>clock_timestamp())
  AND computer.kind='desktop' AND computer.revoked_at IS NULL AND computer.enabled";
const IS_COMPUTER: &str =
    "SELECT EXISTS(SELECT FROM library.clients WHERE kind='desktop' AND id=$1)";

#[derive(Clone)]
pub struct Connections {
    pool: PgPool,
}
impl Connections {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    /// How a request stands, with the number that it got first.
    async fn asked_before(&self, request: Uuid, key: &[u8; 32]) -> Result<ConnectionReply> {
        let mut reply = self.state(request, key).await?;
        if reply.state == ConnectionState::Waiting {
            let kept: Option<serde_json::Value> = sqlx::query_scalar(NUMBERS)
                .bind(request)
                .bind(key.as_slice())
                .fetch_optional(&self.pool)
                .await
                .map_err(database_error)?;
            let numbers = Numbers::kept(&kept.unwrap_or_default())?;
            reply.number = numbers.map(|numbers| hex::encode(numbers.server));
        }
        Ok(reply)
    }
    /// Adds which computer it is now.
    async fn reply(&self, request: Uuid, answer: &str) -> Result<ConnectionReply> {
        let state: ConnectionState = serde_json::from_value(json!(answer))
            .map_err(|_| Error::broken("Stored connection data is invalid."))?;
        let agent_id = if state == ConnectionState::Accepted {
            sqlx::query_scalar(ACCEPTED_AS)
                .bind(request)
                .fetch_one(&self.pool)
                .await
                .map_err(database_error)?
        } else {
            None
        };
        Ok(ConnectionReply {
            state,
            agent_id,
            number: None,
        })
    }
}
fn stored<'r, T: sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>>(
    row: &'r PgRow,
    column: &str,
) -> Result<T> {
    row.try_get(column).map_err(database_error)
}
fn time(row: &PgRow, column: &str) -> Result<DateTime<Utc>> {
    stored(row, column)
}
fn computer(row: &PgRow) -> Result<ConnectedComputer> {
    Ok(ConnectedComputer {
        id: stored(row, "id")?,
        name: stored(row, "name")?,
        os_name: stored::<Option<_>>(row, "os_name")?.unwrap_or_default(),
        app_version: stored::<Option<_>>(row, "app_version")?.unwrap_or_default(),
        connected: stored(row, "enabled")?,
        sets: 0,
        since: time(row, "created_at")?.into(),
        last_seen: stored::<Option<DateTime<Utc>>>(row, "last_seen_at")?.map(Into::into),
    })
}

#[async_trait::async_trait]
impl ConnectionDesk for Connections {
    async fn ask(
        &self,
        asked: &ConnectionAsk,
        numbers: Option<&Numbers>,
    ) -> Result<ConnectionReply> {
        let key = hash_of(&asked.key_sha256)?;
        if asked.number.is_some() && numbers.is_none() {
            return self.asked_before(asked.request_id, &key).await;
        }
        let mut capabilities = asked.capabilities.clone();
        Numbers::keep(numbers, &mut capabilities);
        let answer: String =
            sqlx::query_scalar("SELECT library.request_connection($1,$2,$3,$4,$5,$6,$7)")
                .bind(asked.request_id)
                .bind(key.as_slice())
                .bind(shown_name(&asked.name))
                .bind(shown_name(&asked.os_name))
                .bind(shown_name(&asked.app_version))
                .bind(asked.protocol_version as i32)
                .bind(&capabilities)
                .fetch_one(&self.pool)
                .await
                .map_err(rule_error)?;
        if asked.number.is_some() && answer == "waiting" {
            return self.asked_before(asked.request_id, &key).await;
        }
        self.reply(asked.request_id, &answer).await
    }
    async fn state(&self, request: Uuid, key_sha256: &[u8; 32]) -> Result<ConnectionReply> {
        let answer: String = sqlx::query_scalar("SELECT library.connection_state($1,$2)")
            .bind(request)
            .bind(key_sha256.as_slice())
            .fetch_one(&self.pool)
            .await
            .map_err(rule_error)?;
        self.reply(request, &answer).await
    }
    async fn withdraw(&self, request: Uuid, key_sha256: &[u8; 32]) -> Result<ConnectionReply> {
        sqlx::query(WITHDRAW)
            .bind(request)
            .bind(key_sha256.as_slice())
            .execute(&self.pool)
            .await
            .map_err(database_error)?;
        self.state(request, key_sha256).await
    }
}
#[async_trait::async_trait]
impl ComputerKeys for Connections {
    async fn stored(&self, computer: Uuid) -> Result<Vec<Vec<u8>>> {
        sqlx::query_scalar(KEYS)
            .bind(computer)
            .fetch_all(&self.pool)
            .await
            .map_err(database_error)
    }
}
#[async_trait::async_trait]
impl ComputerDesk for Connections {
    async fn computers(&self) -> Result<(Vec<WaitingComputer>, Vec<ConnectedComputer>)> {
        // The newest first, those that are connected before the others.
        let known = format!(
            "SELECT * FROM (SELECT id,name,os_name,app_version,enabled,created_at,{HEARD_AT} AS last_seen_at
               FROM library.clients computer WHERE kind='desktop') computers
             ORDER BY enabled DESC,coalesce(last_seen_at,created_at) DESC,id"
        );
        let (waiting, computers) = tokio::try_join!(
            sqlx::query(WAITING).fetch_all(&self.pool),
            sqlx::query(&known).fetch_all(&self.pool),
        )
        .map_err(database_error)?;
        let mut computers = computers.iter().map(computer).collect::<Result<Vec<_>>>()?;
        let mut db = self.pool.acquire().await.map_err(database_error)?;
        let sets = chosen::sets(&mut db).await?;
        for computer in &mut computers {
            computer.sets = sets.get(&computer.id).copied().unwrap_or_default();
        }
        let mut machines = Vec::new();
        for row in &waiting {
            let capabilities = stored(row, "capabilities")?;
            machines.push(known_machine(&mut db, &capabilities, time(row, "created_at")?).await?);
        }
        let waiting = waiting
            .iter()
            .zip(machines)
            .map(|(row, machine)| {
                let (request, key): (Uuid, Vec<u8>) =
                    (stored(row, "id")?, stored(row, "token_sha256")?);
                let key = <&[u8; 32]>::try_from(key.as_slice())
                    .map_err(|_| Error::broken("Stored connection data is invalid."))?;
                let numbers = Numbers::kept(&stored(row, "capabilities")?)?;
                let name: String = stored(row, "name")?;
                let same = |id| computers.iter().find(|computer| computer.id == id);
                let named = |computer: &&ConnectedComputer| before_under(&name, &computer.name);
                let known = machine
                    .and_then(same)
                    .or_else(|| computers.iter().find(named))
                    .map(|computer| KnownComputer {
                        id: computer.id,
                        name: computer.name.clone(),
                        last_seen: computer.last_seen.clone(),
                        same_machine: machine == Some(computer.id),
                    });
                Ok(WaitingComputer {
                    request,
                    digits: numbers.map_or_else(
                        || six_digits(request, key),
                        |numbers| numbers.digits(request, key),
                    ),
                    name,
                    os_name: stored::<Option<_>>(row, "os_name")?.unwrap_or_default(),
                    app_version: stored::<Option<_>>(row, "app_version")?.unwrap_or_default(),
                    asked_at: time(row, "created_at")?.into(),
                    until: time(row, "expires_at")?.into(),
                    known,
                })
            })
            .collect::<Result<_>>()?;
        Ok((waiting, computers))
    }
    async fn accept(&self, request: Uuid, same: Option<Uuid>, who: &str) -> Result<Uuid> {
        let mut db = self.pool.begin().await.map_err(database_error)?;
        lock_work(&mut db).await?;
        let asked = sqlx::query(ASKED)
            .bind(request)
            .fetch_optional(&mut *db)
            .await
            .map_err(database_error)?;
        let mut same = same;
        if let Some(row) = asked.as_ref().filter(|_| same.is_none()) {
            let capabilities = stored(row, "capabilities")?;
            same = known_machine(&mut db, &capabilities, time(row, "created_at")?).await?;
        }
        if let Some(same) = same {
            let known: bool = sqlx::query_scalar(IS_COMPUTER)
                .bind(same)
                .fetch_one(&mut *db)
                .await
                .map_err(database_error)?;
            if !known {
                return Err(Error::not_found("Client does not exist."));
            }
        }
        let first: bool = sqlx::query_scalar(IS_WAITING)
            .bind(request)
            .fetch_one(&mut *db)
            .await
            .map_err(database_error)?;
        if let Some(same) = same.filter(|_| first) {
            ends_before(&mut db, same).await?;
        }
        let computer: Option<Uuid> = sqlx::query_scalar("SELECT library.accept_connection($1,$2)")
            .bind(request)
            .bind(same)
            .fetch_one(&mut *db)
            .await
            .map_err(rule_error)?;
        let computer = computer.ok_or_else(request_ended)?;
        if let Some(row) = asked.filter(|_| first && same.is_some()) {
            // Another machine may take the place of the one that was sold.
            sqlx::query(RENAME)
                .bind(computer)
                .bind(stored::<String>(&row, "name")?)
                .execute(&mut *db)
                .await
                .map_err(database_error)?;
        }
        let event = AuditEvent {
            actor_type: "admin",
            actor_id: who,
            action: "agent.accept",
            target_type: "agent",
            target_id: Some(&computer.to_string()),
            detail: json!({"request": request, "same": same.is_some()}),
        };
        record(&mut db, event).await?;
        db.commit().await.map_err(database_error)?;
        Ok(computer)
    }
    async fn decline(&self, request: Uuid, who: &str) -> Result<()> {
        let mut db = self.pool.begin().await.map_err(database_error)?;
        let declined: bool = sqlx::query_scalar("SELECT library.decline_connection($1)")
            .bind(request)
            .fetch_one(&mut *db)
            .await
            .map_err(rule_error)?;
        if !declined {
            return Err(request_ended());
        }
        let event = AuditEvent {
            actor_type: "admin",
            actor_id: who,
            action: "agent.decline",
            target_type: "connection_request",
            target_id: Some(&request.to_string()),
            detail: json!({}),
        };
        record(&mut db, event).await?;
        db.commit().await.map_err(database_error)
    }
}
