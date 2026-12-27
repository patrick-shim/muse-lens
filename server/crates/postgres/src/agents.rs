//! Client identity/enrollment and separate credential-free administration capabilities.
#[path = "compact/agents.rs"]
mod compact;
use super::{
    audit::{AuditEvent, record},
    idempotency::{self, MutationIdentity, ReplayDecoration},
};
use chrono::{DateTime, Utc};
use muselens_core::control::{AgentRecord, AuthenticatedAgent, AuthenticationMode, MutationReply};
use muselens_core::{
    Error, Result, canonical,
    contracts::{Validate, agents::*},
    security::{
        derive_agent_token, derive_lease_token, hash_token, random_token, verify_constant_time,
    },
};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use uuid::Uuid;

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
impl muselens_core::control::AgentAdministration for AgentAdministrationRepository {
    async fn list_agents(&self) -> Result<Vec<AgentRecord>> {
        let rows: Vec<Value> = sqlx::query_scalar(compact::LIST)
            .fetch_all(&self.pool)
            .await
            .map_err(super::database_error)?;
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
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query(compact::ENROLL)
            .bind(id)
            .bind(hash_token(&code))
            .bind(label)
            .bind(actor)
            .bind(lifetime_minutes as i32)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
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
        transaction.commit().await.map_err(super::database_error)?;
        Ok(code)
    }
    async fn revoke_agent(&self, agent_id: Uuid, actor: &str) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        let name: Option<String> = sqlx::query_scalar(compact::DISABLE)
            .bind(agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let name = name.ok_or_else(|| Error::not_found("Client does not exist."))?;
        sqlx::query(compact::REVOKE)
            .bind(agent_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "admin",
                actor_id: actor,
                action: "agent.revoke",
                target_type: "agent",
                target_id: Some(&agent_id.to_string()),
                detail: json!({"name":name}),
            },
        )
        .await?;
        transaction.commit().await.map_err(super::database_error)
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
impl muselens_core::control::Agents for AgentRepository {
    async fn enroll_agent(
        &self,
        request: &EnrollmentRequest,
        request_id: Uuid,
    ) -> Result<EnrollmentResponse> {
        request.validate()?;
        if request.protocol_version != self.protocol_version {
            return Err(Error::conflict("Client protocol version is unsupported."));
        }
        let digest = canonical::request_digest("agent.enroll", request)?;
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        let enrollment = sqlx::query(compact::CODE)
            .bind(hash_token(&request.enrollment_code))
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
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
            transaction.commit().await.map_err(super::database_error)?;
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
        let agent_id = Uuid::new_v4();
        let token = derive_agent_token(&self.token_key, agent_id, request_id);
        sqlx::query(compact::DESKTOP)
            .bind(agent_id)
            .bind(&request.name)
            .bind(request.os_name.as_str())
            .bind(&request.app_version)
            .bind(request.protocol_version as i32)
            .bind(&request.capabilities)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        sqlx::query(compact::CREDENTIAL)
            .bind(Uuid::new_v4())
            .bind(agent_id)
            .bind(hash_token(&token))
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        sqlx::query(compact::CONSUME)
            .bind(agent_id)
            .bind(request_id)
            .bind(digest)
            .bind(enrollment.get::<Uuid, _>("id"))
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "agent",
                actor_id: &agent_id.to_string(),
                action: "agent.enroll",
                target_type: "agent",
                target_id: Some(&agent_id.to_string()),
                detail: json!({"name":request.name,"os_name":request.os_name}),
            },
        )
        .await?;
        transaction.commit().await.map_err(super::database_error)?;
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
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if readonly {
            sqlx::query("SET TRANSACTION READ ONLY")
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
        }
        let query = if readonly {
            compact::LOOKUP
        } else {
            compact::TOUCH
        };
        let row = sqlx::query(query)
            .bind(agent_id)
            .bind(hash_token(token))
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::unauthorized("Client credential is invalid."))?;
        let agent = AuthenticatedAgent {
            id: row.get("id"),
            name: row.get("name"),
            os_name: row.get("os_name"),
            protocol_version: row.get("protocol_version"),
            capabilities: row.get("capabilities"),
        };
        transaction.commit().await.map_err(super::database_error)?;
        Ok(agent)
    }
    async fn heartbeat_agent(
        &self,
        agent_id: Uuid,
        request: &AgentHeartbeatRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<AgentHeartbeatResponse>> {
        request.validate()?;
        if request.protocol_version != self.protocol_version {
            return Err(Error::conflict("Client protocol version is unsupported."));
        }
        let digest = canonical::request_digest("agent.heartbeat", request)?;
        let identity = MutationIdentity {
            agent_id,
            request_id,
            operation: "agent.heartbeat",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(response) =
            idempotency::load(&mut transaction, &identity, ReplayDecoration::Exact).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(response));
        }
        let time: Option<DateTime<Utc>> = sqlx::query_scalar(compact::HEARTBEAT)
            .bind(&request.app_version)
            .bind(request.protocol_version as i32)
            .bind(&request.capabilities)
            .bind(agent_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let response = AgentHeartbeatResponse {
            server_time: time
                .ok_or_else(|| Error::unauthorized("Client is disabled or missing."))?
                .into(),
            protocol_version: self.protocol_version,
            agent_status: AgentHeartbeatResponseAgentStatus::Online,
        };
        idempotency::store(&mut transaction, &identity, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
    async fn reconcile_idempotency(
        &self,
        agent_id: Uuid,
        request: &IdempotencyReconcileRequest,
    ) -> Result<IdempotencyReconcileResponse> {
        request.validate()?;
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let row = sqlx::query(compact::RECEIPT)
            .bind(agent_id)
            .bind(request.request_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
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
                return Err(Error::conflict(
                    "Idempotency receipt digest does not match.",
                ));
            }
            let mut body: Value = row.get("response_body");
            let object = body
                .as_object_mut()
                .ok_or_else(|| Error::conflict("Stored receipt is invalid."))?;
            if object
                .remove("operation")
                .and_then(|v| v.as_str().map(str::to_owned))
                .as_deref()
                != Some(request.operation.as_str())
            {
                return Err(Error::conflict(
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
                    .map_err(|_| Error::conflict("Stored lease identity is invalid."))?;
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
        transaction.commit().await.map_err(super::database_error)?;
        Ok(response)
    }
}
