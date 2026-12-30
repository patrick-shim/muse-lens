//! Client identity/enrollment and separate credential-free administration capabilities.
mod statements;
use crate::{
    base::{
        audit::{AuditEvent, record},
        expiry,
        idempotency::{self, Mutation, MutationIdentity, ReplayDecoration},
    },
    collection::chosen,
};
use chrono::{DateTime, TimeDelta, Utc};
use muselens_core::collection::chosen::Leaves;
use muselens_core::computers::connecting::{HEARD_WITHIN, better_name, told_machine};
use muselens_core::computers::server_identity::stored_hash;
use muselens_core::names::computer_names::{is_placeholder, shown_name};
use muselens_core::services::control::{
    AgentRecord, AuthenticatedAgent, AuthenticationMode, MutationReply,
};
use muselens_core::{
    Error, Result,
    base::{
        canonical,
        refusals::Refusal,
        security::{
            derive_agent_token, derive_lease_token, hash_token, random_token, verify_constant_time,
        },
    },
    contracts::{Validate, agents::*},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
pub(crate) use statements::RENAME;
use uuid::Uuid;

/// Who did it: the owner, or the computer itself.
fn actor_type(actor: &str, computer: Uuid) -> &'static str {
    if actor == computer.to_string() {
        "agent"
    } else {
        "admin"
    }
}
/// Before the rows of the work, like everything that takes or ends a lease.
pub(crate) async fn lock_work(db: &mut PgConnection) -> Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(expiry::BROWSER_LOCK)
        .execute(db)
        .await
        .map(drop)
        .map_err(crate::database_error)
}
/// Its keys open nothing any more, and nobody waits for the work that it had. Call `lock_work`
/// before.
pub(crate) async fn ends_before(
    transaction: &mut Transaction<'_, Postgres>,
    computer: Uuid,
) -> Result<()> {
    for sql in [statements::REVOKE, statements::LET_GO] {
        sqlx::query(sql)
            .bind(computer)
            .execute(&mut **transaction)
            .await
            .map_err(crate::database_error)?;
    }
    expiry::expire_leases(transaction).await?;
    chosen::forget_picks(transaction, computer).await
}
/// The computer that this machine was before, if none of its number runs now. Two copies of one
/// virtual machine have the same, and stay two computers.
pub(crate) async fn known_machine(
    db: &mut PgConnection,
    capabilities: &Value,
    asked_at: DateTime<Utc>,
) -> Result<Option<Uuid>> {
    let Some(machine) = told_machine(capabilities) else {
        return Ok(None);
    };
    sqlx::query_scalar(statements::SAME_MACHINE)
        .bind(machine)
        .bind(asked_at - TimeDelta::seconds(HEARD_WITHIN))
        .fetch_optional(db)
        .await
        .map_err(crate::database_error)
}

#[derive(Clone)]
pub struct AgentAdministrationRepository {
    pool: PgPool,
}
impl AgentAdministrationRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl muselens_core::services::control::AgentAdministration for AgentAdministrationRepository {
    async fn list_agents(&self) -> Result<Vec<AgentRecord>> {
        let rows: Vec<Value> = sqlx::query_scalar(statements::LIST)
            .fetch_all(&self.pool)
            .await
            .map_err(crate::database_error)?;
        rows.into_iter()
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|_| Error::conflict("Stored client metadata is invalid."))
            })
            .collect()
    }
    async fn create_enrollment_code(
        &self,
        actor: &str,
        label: Option<&str>,
        lifetime_minutes: i64,
    ) -> Result<String> {
        if !(1..=1440).contains(&lifetime_minutes) {
            return Err(Error::invalid("Enrollment lifetime is outside its bound."));
        }
        let code = format!("igenroll1.{}", random_token(32));
        let id = Uuid::new_v4();
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        sqlx::query(statements::ENROLL)
            .bind(id)
            .bind(hash_token(&code))
            .bind(label)
            .bind(actor)
            .bind(lifetime_minutes as i32)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "admin",
                actor_id: actor,
                action: "agent.enrollment_code.create",
                target_type: "enrollment_code",
                target_id: Some(&id.to_string()),
                detail: json!({}),
            },
        )
        .await?;
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(code)
    }
    async fn revoke_agent(&self, agent_id: Uuid, sets: Leaves, actor: &str) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        lock_work(&mut transaction).await?;
        let name: Option<String> = sqlx::query_scalar(statements::DISABLE)
            .bind(agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let name = name.ok_or_else(|| Error::not_found("Client does not exist."))?;
        ends_before(&mut transaction, agent_id).await?;
        let left = chosen::leave(&mut transaction, agent_id, None, sets, actor).await?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: actor_type(actor, agent_id),
                actor_id: actor,
                action: "agent.revoke",
                target_type: "agent",
                target_id: Some(&agent_id.to_string()),
                detail: json!({"name":name,"sets_left":left}),
            },
        )
        .await?;
        transaction.commit().await.map_err(crate::database_error)
    }
    async fn name_agent(&self, agent_id: Uuid, name: &str, actor: &str) -> Result<String> {
        let name = shown_name(name);
        if name.is_empty() || is_placeholder(&name) {
            return Err(Error::invalid("The name of the computer says nothing."));
        }
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        // No other computer gets this name meanwhile.
        lock_work(&mut transaction).await?;
        let before: Option<String> = sqlx::query_scalar(statements::NAME)
            .bind(agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let before = before.ok_or_else(|| Error::not_found("Client does not exist."))?;
        if before == name {
            return Ok(name);
        }
        let renamed = sqlx::query(RENAME)
            .bind(agent_id)
            .bind(&name)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        if renamed.rows_affected() == 0 {
            return Err(Error::refused(
                Refusal::ComputerNameTaken,
                "Another computer has this name.",
            ));
        }
        record(
            &mut transaction,
            AuditEvent {
                actor_type: actor_type(actor, agent_id),
                actor_id: actor,
                action: "agent.rename",
                target_type: "agent",
                target_id: Some(&agent_id.to_string()),
                detail: json!({"before":before,"name":name}),
            },
        )
        .await?;
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(name)
    }
}
#[derive(Clone)]
pub struct AgentRepository {
    pool: PgPool,
    protocol_version: i64,
    token_key: Vec<u8>,
}
impl AgentRepository {
    pub fn new(pool: PgPool, protocol_version: i64, token_key: Vec<u8>) -> Result<Self> {
        if token_key.len() < 32 || protocol_version != 1 {
            return Err(Error::invalid(
                "Client protocol and signing configuration are invalid.",
            ));
        }
        Ok(Self {
            pool,
            protocol_version,
            token_key,
        })
    }
}
#[async_trait::async_trait]
impl muselens_core::services::control::Agents for AgentRepository {
    async fn enroll_agent(
        &self,
        request: &EnrollmentRequest,
        request_id: Uuid,
    ) -> Result<EnrollmentResponse> {
        request.validate()?;
        if request.protocol_version != self.protocol_version {
            return Err(Error::refused(
                Refusal::AppUnsupported,
                "Client protocol version is unsupported.",
            ));
        }
        let digest = canonical::request_digest("agent.enroll", request)?;
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        lock_work(&mut transaction).await?;
        let enrollment = sqlx::query(statements::CODE)
            .bind(hash_token(&request.enrollment_code))
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| Error::unauthorized("Enrollment code is invalid or expired."))?;
        if enrollment
            .get::<Option<DateTime<Utc>>, _>("used_at")
            .is_some()
        {
            if enrollment.get::<Option<Uuid>, _>("request_id") != Some(request_id)
                || enrollment
                    .get::<Option<Vec<u8>>, _>("request_sha256")
                    .is_none_or(|old| !verify_constant_time(&old, &digest))
            {
                return Err(Error::unauthorized(
                    "Enrollment code was consumed by another request.",
                ));
            }
            let agent_id: Uuid = enrollment.get("used_by_agent_id");
            let token = derive_agent_token(&self.token_key, agent_id, request_id);
            transaction.commit().await.map_err(crate::database_error)?;
            return Ok(EnrollmentResponse {
                agent_id,
                agent_token: token,
                protocol_version: self.protocol_version,
            });
        }
        if !enrollment.get::<bool, _>("valid") {
            return Err(Error::unauthorized(
                "Enrollment code is invalid or expired.",
            ));
        }
        let name = shown_name(&request.name);
        let known = known_machine(&mut transaction, &request.capabilities, Utc::now()).await?;
        if let Some(known) = known {
            ends_before(&mut transaction, known).await?;
        }
        let agent_id = known.unwrap_or_else(Uuid::new_v4);
        let token = derive_agent_token(&self.token_key, agent_id, request_id);
        let desktop = if known.is_some() {
            statements::DESKTOP_AGAIN
        } else {
            statements::DESKTOP
        };
        sqlx::query(desktop)
            .bind(agent_id)
            .bind(&name)
            .bind(request.os_name.as_str())
            .bind(&request.app_version)
            .bind(request.protocol_version as i32)
            .bind(&request.capabilities)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        sqlx::query(statements::CREDENTIAL)
            .bind(Uuid::new_v4())
            .bind(agent_id)
            .bind(hash_token(&token))
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        sqlx::query(statements::CONSUME)
            .bind(agent_id)
            .bind(request_id)
            .bind(digest)
            .bind(enrollment.get::<Uuid, _>("id"))
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "agent",
                actor_id: &agent_id.to_string(),
                action: "agent.enroll",
                target_type: "agent",
                target_id: Some(&agent_id.to_string()),
                detail: json!({"name":name,"os_name":request.os_name,"same":known.is_some()}),
            },
        )
        .await?;
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(EnrollmentResponse {
            agent_id,
            agent_token: token,
            protocol_version: self.protocol_version,
        })
    }
    async fn authenticate_agent(
        &self,
        agent_id: Uuid,
        token: &str,
        mode: AuthenticationMode,
    ) -> Result<AuthenticatedAgent> {
        let readonly = matches!(mode, AuthenticationMode::ReadOnly);
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        if readonly {
            sqlx::query("SET TRANSACTION READ ONLY")
                .execute(&mut *transaction)
                .await
                .map_err(crate::database_error)?;
        }
        let query = if readonly {
            statements::LOOKUP
        } else {
            statements::TOUCH
        };
        let row = sqlx::query(query)
            .bind(agent_id)
            .bind(stored_hash(token))
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| Error::unauthorized("Client credential is invalid."))?;
        let agent = AuthenticatedAgent {
            id: row.get("id"),
            name: row.get("name"),
            os_name: row.get("os_name"),
            protocol_version: row.get("protocol_version"),
            capabilities: row.get("capabilities"),
        };
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(agent)
    }
    async fn agent_runs(&self, agent_id: Uuid, version: &str) -> Result<()> {
        sqlx::query(statements::RUNS)
            .bind(agent_id)
            .bind(version)
            .execute(&self.pool)
            .await
            .map_err(crate::database_error)?;
        Ok(())
    }
    async fn heartbeat_agent(
        &self,
        agent_id: Uuid,
        request: &AgentHeartbeatRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<AgentHeartbeatResponse>> {
        request.validate()?;
        if request.protocol_version != self.protocol_version {
            return Err(Error::refused(
                Refusal::AppUnsupported,
                "Client protocol version is unsupported.",
            ));
        }
        let digest = canonical::request_digest("agent.heartbeat", request)?;
        let identity = MutationIdentity {
            agent_id,
            request_id,
            operation: "agent.heartbeat",
            request_sha256: &digest,
        };
        let mut transaction =
            match idempotency::begin(&self.pool, &identity, ReplayDecoration::Exact).await? {
                Mutation::Fresh(transaction) => transaction,
                Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
            };
        let beat = sqlx::query(statements::HEARTBEAT)
            .bind(&request.app_version)
            .bind(request.protocol_version as i32)
            .bind(&request.capabilities)
            .bind(agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let called: Option<String> = beat.as_ref().map(|row| row.get("name"));
        if let Some(name) = called.and_then(|now| better_name(&now, &request.capabilities)) {
            sqlx::query(statements::GIVE_NAME)
                .bind(agent_id)
                .bind(name)
                .execute(&mut *transaction)
                .await
                .map_err(crate::database_error)?;
        }
        // Its files were copied to another machine, or the machine got another board. When both run
        // they are one computer to the server, and one of them works at a time.
        let before: Option<Value> = beat.as_ref().and_then(|row| row.get("before"));
        let before = before.as_ref().and_then(told_machine);
        if before.is_some_and(|before| {
            told_machine(&request.capabilities).is_some_and(|now| now != before)
        }) {
            tracing::warn!(
                event = "computer_moved",
                stage = "agents",
                "A computer runs on another machine than before with the same key"
            );
        }
        let time: Option<DateTime<Utc>> = beat.map(|row| row.get("now"));
        let response = AgentHeartbeatResponse {
            server_time: time
                .ok_or_else(|| Error::unauthorized("Client is disabled or missing."))?
                .into(),
            protocol_version: self.protocol_version,
            agent_status: AgentHeartbeatResponseAgentStatus::Online,
        };
        idempotency::accept(transaction, &identity, response).await
    }
    async fn reconcile_idempotency(
        &self,
        agent_id: Uuid,
        request: &IdempotencyReconcileRequest,
    ) -> Result<IdempotencyReconcileResponse> {
        request.validate()?;
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let row = sqlx::query(statements::RECEIPT)
            .bind(agent_id)
            .bind(request.request_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let mut response = IdempotencyReconcileResponse {
            request_id: request.request_id,
            operation: request.operation.clone(),
            request_sha256: request.request_sha256.clone(),
            found: row.is_some(),
            response_status: None,
            response_body: None,
        };
        if let Some(row) = row {
            let expected = hex::decode(&request.request_sha256)
                .map_err(|_| Error::invalid("The request digest is invalid."))?;
            if !verify_constant_time(&row.get::<Vec<u8>, _>("request_sha256"), &expected) {
                return Err(Error::refused(
                    Refusal::AnswerDiffers,
                    "Idempotency receipt digest does not match.",
                ));
            }
            let mut body: Value = row.get("response_body");
            let object = body
                .as_object_mut()
                .ok_or_else(|| Error::broken("Stored receipt is invalid."))?;
            if object
                .remove("operation")
                .and_then(|v| v.as_str().map(str::to_owned))
                .as_deref()
                != Some(request.operation.as_str())
            {
                return Err(Error::refused(
                    Refusal::AnswerDiffers,
                    "Idempotency receipt belongs to another operation.",
                ));
            }
            let no_work = request.operation == "job.claim"
                && object.remove("no_work") == Some(Value::Bool(true));
            if request.operation == "job.claim"
                && !no_work
                && let Some(id) = object.get("run_id").and_then(Value::as_str)
            {
                let run = Uuid::parse_str(id)
                    .map_err(|_| Error::broken("Stored lease identity is invalid."))?;
                object.insert(
                    "lease_token".into(),
                    json!(derive_lease_token(&self.token_key, run, request.request_id)),
                );
            }
            response.response_status = Some(row.get::<i32, _>("response_status") as i64);
            if !no_work {
                response.response_body = Some(body);
            }
        }
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(response)
    }
}
