//! Finite campaigns, fenced browser attempts and durable completion state.
use super::{
    audit::{AuditEvent, record},
    covered_posts::ProfileCoverage,
    discovery::{self, DiscoveryReclaim},
    idempotency::{self, MutationIdentity, ReplayDecoration},
    leases::{self, LeaseIdentity},
    run_order,
};
use chrono::{DateTime, Utc};
use muselens_core::control::{
    AllEnabledSchedule, AuthenticatedAgent, ClaimOutcome, JobListCursor, JobListItem, JobListPage,
    JobListPosition, JobListQuery, JobListView, MAX_QUEUE_CANCEL_JOBS, MutationReply,
    QueueCancelPreview, QueueCancelTarget, validate_queue_cancel_job_ids,
};
use muselens_core::limits::{ARCHIVE_FOLDER_UNREADABLE, CHECK_AGAIN};
use muselens_core::{
    Error, Result, canonical,
    configuration::ValidatedConfiguration,
    contracts::{Validate, jobs::*, web::ProfilePriority},
    media::CLIENT_EXECUTION,
    processing::validate_capabilities,
    scheduling::resolve_claim_browser,
    security::{derive_lease_token, hash_token},
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

pub(crate) const BROWSER_LOCK: i64 = 1_144_711_904;

pub(crate) async fn post_skip_enabled(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<bool> {
    Ok(post_skip_contract(transaction, job_id, run_id)
        .await?
        .is_some())
}

pub(crate) async fn post_skip_contract(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<Option<i64>> {
    sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_01.sql"))
        .bind(job_id.to_string())
        .bind(run_id.to_string())
        .fetch_one(&mut **transaction)
        .await
        .map_err(super::database_error)
}

pub(crate) async fn ownership_skip_enabled(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<bool> {
    sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_02.sql"))
        .bind(job_id.to_string())
        .bind(run_id.to_string())
        .fetch_one(&mut **transaction)
        .await
        .map_err(super::database_error)
}

#[derive(Clone)]
pub struct JobAdministrationRepository {
    pool: PgPool,
}
impl JobAdministrationRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl muselens_core::control::JobAdministration for JobAdministrationRepository {
    async fn list_jobs(&self, query: &JobListQuery) -> Result<JobListPage> {
        const PAGE_SIZE: usize = 50;
        let (cursor, ascending) = match query.position {
            JobListPosition::Newest => (None, false),
            JobListPosition::Older(cursor) => (Some(cursor), false),
            JobListPosition::Newer(cursor) => (Some(cursor), true),
        };
        let rows: Vec<Value> = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_03.sql"))
            .bind(query.view == JobListView::Active)
            .bind(query.pinned_username.as_deref())
            .bind(cursor.map(|cursor| cursor.created_at))
            .bind(cursor.map(|cursor| cursor.id))
            .bind(ascending)
            .bind(PAGE_SIZE as i64 + 1)
            .fetch_all(&self.pool)
            .await
            .map_err(super::database_error)?;
        let has_more = rows.len() > PAGE_SIZE;
        let mut jobs: Vec<JobListItem> = rows
            .into_iter()
            .take(PAGE_SIZE)
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|_| Error::conflict("Stored job summary is invalid."))
            })
            .collect::<Result<_>>()?;
        if ascending {
            jobs.reverse();
        }
        let key = |job: &JobListItem| JobListCursor {
            created_at: job.created_at,
            id: job.id,
        };
        let older = if (ascending && cursor.is_some()) || (!ascending && has_more) {
            jobs.last().map(key)
        } else {
            None
        };
        let newer = if (ascending && has_more) || (!ascending && cursor.is_some()) {
            jobs.first().map(key)
        } else {
            None
        };
        let all_enabled_schedule = if query.view == JobListView::Active
            && query.pinned_username.is_none()
            && cursor.is_none()
        {
            let outcome: Option<Value> =
                sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_04.sql"))
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(super::database_error)?;
            outcome
                .map(|value| {
                    serde_json::from_value::<AllEnabledSchedule>(value).map_err(|_| {
                        Error::conflict("Stored All enabled scheduling result is invalid.")
                    })
                })
                .transpose()?
        } else {
            None
        };
        Ok(JobListPage {
            jobs,
            all_enabled_schedule,
            newer,
            older,
        })
    }
    async fn cancel_job(&self, job_id: Uuid, actor: &str) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        let count = sqlx::query(include_str!("../sql/compact/jobs/jobs_05.sql"))
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .rows_affected();
        if count == 0 {
            return Err(Error::not_found("Active job does not exist."));
        }
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "admin",
                actor_id: actor,
                action: "job.cancel_request",
                target_type: "job",
                target_id: Some(&job_id.to_string()),
                detail: json!({}),
            },
        )
        .await?;
        transaction.commit().await.map_err(super::database_error)
    }
    async fn preview_queue_cancel(&self, job_ids: &[Uuid]) -> Result<Vec<QueueCancelPreview>> {
        validate_queue_cancel_job_ids(job_ids)?;
        let mut connection = self.pool.acquire().await.map_err(super::database_error)?;
        idle_queue_jobs(&mut connection, job_ids).await
    }
    async fn cancel_queue_jobs(
        &self,
        selection: &[QueueCancelTarget],
        actor: &str,
    ) -> Result<usize> {
        let mut expected: Vec<_> = selection
            .iter()
            .copied()
            .take(MAX_QUEUE_CANCEL_JOBS + 1)
            .collect();
        expected.sort_unstable_by_key(|target| target.job_id);
        let ids: Vec<_> = expected.iter().map(|target| target.job_id).collect();
        validate_queue_cancel_job_ids(&ids)?;
        if expected.iter().any(|target| {
            target.configuration_revision_id < 1
                || target.latest_run_id.is_some_and(|id| id.is_nil())
        }) {
            return Err(Error::invalid("Invalid reviewed queue job identity."));
        }

        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(BROWSER_LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let locked: Vec<Uuid> = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_06.sql"))
            .bind(&ids)
            .fetch_all(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        if locked != ids {
            return Err(queue_cancel_conflict());
        }
        // Check after taking the locks so an intervening claim and release cannot
        // make an old review current just because the job is queued again.
        let current = idle_queue_jobs(&mut transaction, &ids).await?;
        if current
            .iter()
            .map(|item| item.target)
            .ne(expected.iter().copied())
        {
            return Err(queue_cancel_conflict());
        }
        let changed = sqlx::query(include_str!("../sql/compact/jobs/jobs_07.sql"))
            .bind(&ids)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .rows_affected();
        if changed != ids.len() as u64 {
            return Err(queue_cancel_conflict());
        }
        for target in expected {
            record(
                &mut transaction,
                AuditEvent {
                    actor_type: "admin",
                    actor_id: actor,
                    action: "job.cancel_request",
                    target_type: "job",
                    target_id: Some(&target.job_id.to_string()),
                    detail: json!({"queue_cleanup": true, "reviewed": target}),
                },
            )
            .await?;
        }
        transaction.commit().await.map_err(super::database_error)?;
        Ok(ids.len())
    }
}

fn queue_cancel_conflict() -> Error {
    Error::conflict(
        "Selected queue jobs changed or have unsettled work. Refresh Jobs and review again.",
    )
}

async fn idle_queue_jobs(
    connection: &mut PgConnection,
    job_ids: &[Uuid],
) -> Result<Vec<QueueCancelPreview>> {
    let rows: Vec<Value> = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_08.sql"))
        .bind(job_ids)
        .fetch_all(connection)
        .await
        .map_err(super::database_error)?;
    if rows.len() != job_ids.len() {
        return Err(queue_cancel_conflict());
    }
    rows.into_iter()
        .map(|row| serde_json::from_value(row).map_err(|_| queue_cancel_conflict()))
        .collect()
}

fn claim_conflict(request: &ClaimRequest, code: &str, message: &str) -> Error {
    let code = if request.capabilities["claim_conflict_reasons"] == true {
        code
    } else {
        "browser_busy"
    };
    Error::lease(code, message)
}

fn claim_readiness_conflict(request: &ClaimRequest, reason: &str) -> Error {
    let supports_readiness = request.capabilities["claim_readiness_contracts"]
        .as_array()
        .is_some_and(|versions| versions.iter().any(|version| version.as_u64() == Some(1)));
    if supports_readiness {
        let message = match reason {
            "claim_archive_unavailable" => Some("The job's pinned archive is unavailable."),
            "claim_archive_disabled" => Some("The job's pinned archive is disabled."),
            "claim_profile_unavailable" => Some("The job's profile is unavailable or disabled."),
            "claim_processing" => Some("The job is waiting for server processing."),
            "claim_not_due" => Some("The queued job is not due yet."),
            "claim_paused" => Some("The job is paused."),
            _ => None,
        };
        if let Some(message) = message {
            return Error::lease(reason, message);
        }
    }
    claim_conflict(
        request,
        "campaign_waiting",
        "The campaign still has unfinished work; retry this claim later.",
    )
}

#[derive(Clone)]
pub struct JobRepository {
    capacity: super::schema::BrowserCapacity,
    pool: PgPool,
    lease_seconds: i64,
    token_key: Vec<u8>,
    archive_check: bool,
}
impl JobRepository {
    /// A job starts only after the archive worker compared the profile's folder with the
    /// database.
    pub fn with_archive_check(mut self) -> Self {
        self.archive_check = true;
        self
    }
    pub fn with_capacity(mut self, capacity: super::schema::BrowserCapacity) -> Self {
        self.capacity = capacity;
        self
    }

    pub fn new(pool: PgPool, lease_seconds: i64, token_key: Vec<u8>) -> Result<Self> {
        if token_key.len() < 32 || !(30..=900).contains(&lease_seconds) {
            return Err(Error::invalid(
                "Browser lease and signing configuration are invalid.",
            ));
        }
        Ok(Self {
            pool,
            lease_seconds,
            token_key,
            capacity: super::schema::BrowserCapacity::Shared,
            archive_check: false,
        })
    }
}
#[async_trait::async_trait]
impl muselens_core::control::Jobs for JobRepository {
    async fn upgrade_processing(
        &self,
        job_id: Uuid,
        agent: &AuthenticatedAgent,
        request: &ProcessingUpgradeRequest,
        key: Uuid,
    ) -> Result<MutationReply<ProcessingUpgradeResponse>> {
        super::processing_upgrade::upgrade(&self.pool, job_id, agent, request, key).await
    }
    async fn claim_job(
        &self,
        agent: &AuthenticatedAgent,
        request: &ClaimRequest,
        request_id: Uuid,
    ) -> Result<ClaimOutcome> {
        request.validate()?;
        let digest = canonical::request_digest("job.claim", request)?;
        let identity = MutationIdentity {
            agent_id: agent.id,
            request_id,
            operation: "job.claim",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        idempotency::lock_request(&mut transaction, agent.id, request_id).await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(BROWSER_LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        expire_leases(&mut transaction).await?;
        if let Some(mut stored) =
            idempotency::load(&mut transaction, &identity, ReplayDecoration::Exact).await?
        {
            if stored.body["no_work"] == true {
                transaction.commit().await.map_err(super::database_error)?;
                return Ok(ClaimOutcome::NoWork);
            }
            let run = Uuid::parse_str(
                stored.body["run_id"]
                    .as_str()
                    .ok_or_else(|| Error::conflict("Stored claim identity is invalid."))?,
            )
            .map_err(|_| Error::conflict("Stored claim identity is invalid."))?;
            stored.body["lease_token"] =
                json!(derive_lease_token(&self.token_key, run, request_id));
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(ClaimOutcome::Replayed(stored));
        }
        if !request.capabilities["profile_scope_contracts"]
            .as_array()
            .is_some_and(|versions| versions.iter().any(|version| version.as_u64() == Some(1)))
        {
            return Err(Error::lease(
                "client_update_required",
                "Update this client to support finite profile scope version 1 before starting work.",
            ));
        }
        // An app that does not ask for permits would spend the login's shared limit unseen.
        if !request.capabilities["pace_contracts"]
            .as_array()
            .is_some_and(|versions| versions.iter().any(|version| version.as_u64() == Some(1)))
        {
            return Err(Error::lease(
                "client_update_required",
                "Update this client to share the pace of its Instagram login before starting work.",
            ));
        }
        skip_unavailable(&mut transaction, agent.id, request.campaign_id).await?;
        let exhausted = ensure_campaign(&mut transaction, agent.id, request).await?;
        // An app never gets another job while it holds one that ended. It looks at that one,
        // lets it go and asks again.
        if let Some(reason) = held_job(&mut transaction, request).await? {
            transaction.commit().await.map_err(super::database_error)?;
            return Err(claim_readiness_conflict(request, &reason));
        }
        if exhausted {
            idempotency::store(&mut transaction, &identity, 204, &json!({"no_work":true})).await?;
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(ClaimOutcome::NoWork);
        }
        // BROWSER_LOCK serializes this short admission transaction. Partial
        // unique indexes also enforce capacity and ownership at commit.
        let slot: i16 = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_09.sql"))
            .bind(agent.id)
            .bind(match self.capacity {
                super::schema::BrowserCapacity::Shared => 1_i32,
                super::schema::BrowserCapacity::Dedicated => 3_i32,
            })
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| {
                Error::lease(
                    "browser_busy",
                    "This client is already running or all download slots are in use.",
                )
            })?;
        sqlx::query(include_str!("../sql/compact/jobs/refresh_unstarted.sql"))
            .bind(request.campaign_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let next = sqlx::query(include_str!("../sql/compact/jobs/jobs_10.sql"))
            .bind(agent.id)
            .bind(request.campaign_id);
        let next = next
            .bind(ARCHIVE_FOLDER_UNREADABLE)
            .bind(CHECK_AGAIN.as_secs_f64());
        let row = next
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let Some(job) = row else {
            let reason = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_11.sql"))
                .bind(request.campaign_id);
            let reason = reason
                .bind(ARCHIVE_FOLDER_UNREADABLE)
                .bind(CHECK_AGAIN.as_secs_f64());
            let reason: Option<String> = reason
                .fetch_optional(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            if let Some(reason) = reason {
                return Err(claim_readiness_conflict(request, &reason));
            }
            sqlx::query(include_str!("../sql/compact/jobs/jobs_12.sql"))
                .bind(request.campaign_id)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            idempotency::store(&mut transaction, &identity, 204, &json!({"no_work":true})).await?;
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(ClaimOutcome::NoWork);
        };
        if job.get::<String, _>("execution_contract") != CLIENT_EXECUTION {
            return Err(Error::conflict(
                "The job execution contract is not current.",
            ));
        }
        let base = ValidatedConfiguration::new(job.get("config_document"))?;
        let resolved = base.merge(&job.get::<Value, _>("config_overrides_snapshot"))?;
        let policy = resolved.analysis_policy()?;
        if policy.validate_supported().is_err() {
            return Err(Error::lease(
                "processing_upgrade_required",
                "Upgrade this preserved campaign to person-only processing before resuming.",
            ));
        }
        validate_capabilities(&request.capabilities, &policy)?;
        validate_capabilities(&agent.capabilities, &policy)?;
        let browser = resolve_claim_browser(
            &agent.os_name,
            resolved.as_value()["browser"]["provider"]
                .as_str()
                .unwrap_or_default(),
            request.browser_preference.as_str(),
            &agent.capabilities,
            &request.capabilities,
        )?;
        let profile_id: i64 = job.try_get("profile_id").map_err(super::database_error)?;
        let job_id: Uuid = job.get("id");
        let post_skip_contract = request.capabilities["post_skip_contracts"]
            .as_array()
            .and_then(|versions| {
                [2, 1].into_iter().find(|supported| {
                    versions
                        .iter()
                        .any(|version| version.as_i64() == Some(*supported))
                })
            });
        if post_skip_contract.is_none()
            && sqlx::query_scalar::<_, bool>(include_str!("../sql/compact/jobs/jobs_13.sql"))
                .bind(job_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?
        {
            return Err(Error::lease(
                "client_update_required",
                "Update this client to resume a job with recorded acquisition skips.",
            ));
        }
        if post_skip_contract != Some(2)
            && sqlx::query_scalar::<_, bool>(include_str!("../sql/compact/jobs/jobs_14.sql"))
                .bind(profile_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?
        {
            return Err(Error::lease(
                "client_update_required",
                "Update this client to preserve recorded membership ignores for this profile.",
            ));
        }
        let ownership_skips = request.capabilities["ownership_skip_contracts"]
            .as_array()
            .is_some_and(|versions| versions.iter().any(|version| version.as_u64() == Some(1)));
        if !ownership_skips
            && sqlx::query_scalar::<_, bool>(include_str!("../sql/compact/jobs/jobs_15.sql"))
                .bind(job_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?
        {
            return Err(Error::lease(
                "client_update_required",
                "Update this client to resume a job with recorded ownership skips.",
            ));
        }
        if self.archive_check {
            use super::archive_checks::{Gate, gate};
            let reason = match gate(&mut transaction, job_id, profile_id).await? {
                Gate::Open => None,
                Gate::Wait => Some("claim_processing"),
                Gate::Failed => Some("claim_archive_unavailable"),
            };
            if let Some(reason) = reason {
                transaction.commit().await.map_err(super::database_error)?;
                return Err(claim_readiness_conflict(request, reason));
            }
        }
        sqlx::query(include_str!("../sql/compact/jobs/start_job.sql"))
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let mut bootstrap = "anchor_missing".to_owned();
        let mut generation = 0i64;
        let mut anchors = Vec::new();
        let sync = sqlx::query(include_str!("../sql/compact/jobs/jobs_16.sql"))
            .bind(profile_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        if let Some(sync) = sync {
            bootstrap = sync.get("bootstrap_status");
            generation = sync.get("anchor_generation");
            if let Some(scan) = sync.get::<Option<i64>, _>("committed_scan_id") {
                let rows = sqlx::query(include_str!("../sql/compact/jobs/jobs_17.sql"))
                    .bind(scan)
                    .bind(
                        resolved.as_value()["incremental_sync"]["anchor_window"]
                            .as_i64()
                            .unwrap_or(36),
                    )
                    .fetch_all(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
                let mut bytes = 0;
                for row in rows {
                    let anchor = json!({"shortcode":row.get::<String,_>("shortcode"),"position":row.get::<i64,_>("position"),"pin_state":row.get::<String,_>("pin_state")});
                    let size = canonical::to_string(&anchor)?.len() + 1;
                    if bytes + size > 700000 {
                        break;
                    }
                    bytes += size;
                    anchors.push(anchor);
                }
            }
        }
        if bootstrap == "ready" && anchors.is_empty() {
            bootstrap = "anchor_missing".into();
        }
        let covered_posts = if request.capabilities["covered_posts_contracts"]
            .as_array()
            .is_some_and(|versions| versions.iter().any(|version| version.as_u64() == Some(1)))
        {
            let date_from = resolved.as_value()["selection"]["date_from"].as_str();
            let coverage = ProfileCoverage::load(&mut transaction, profile_id, date_from).await?;
            let status = if coverage.full_pass_owed {
                "partial"
            } else {
                "ready"
            };
            bootstrap = status.into();
            Some(coverage.claim_posts())
        } else {
            None
        };
        let run_id = Uuid::new_v4();
        let token = derive_lease_token(&self.token_key, run_id, request_id);
        let storage = json!({"location_key":job.get::<String,_>("storage_location_key"),"archive_uuid":job.get::<Uuid,_>("archive_uuid")});
        let job_type: String = job.get("job_type");
        let cutoff: DateTime<Utc> =
            sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_18.sql"))
                .bind(job_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?;
        let counters = sqlx::query(include_str!("../sql/compact/jobs/jobs_19.sql"))
            .bind(job_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let attempt = i32::try_from(counters.get::<i64, _>("attempt"))
            .map_err(|_| Error::conflict("The browser attempt limit has been reached."))?;
        let fence: i64 = counters.get("fence");
        let expiry: DateTime<Utc> =
            sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_20.sql"))
                .bind(run_id)
                .bind(job_id)
                .bind(attempt)
                .bind(agent.id)
                .bind(&browser)
                .bind(resolved.as_value())
                .bind(canonical::sha256(resolved.as_value())?)
                .bind(&storage)
                .bind(fence)
                .bind(hash_token(&token))
                .bind(self.lease_seconds as f64)
                .bind(slot)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?;
        let resume_discovery = if request.capabilities["resume_discovery_contracts"]
            .as_array()
            .is_some_and(|versions| versions.iter().any(|version| version.as_u64() == Some(1)))
        {
            discovery::reclaim_checkpoint(
                &mut transaction,
                DiscoveryReclaim {
                    job_id,
                    run_id,
                    agent_id: agent.id,
                    fence,
                    browser: &browser,
                    job_type: &job_type,
                    cutoff,
                    configuration: &resolved,
                    storage: &storage,
                },
            )
            .await?
        } else {
            None
        };
        sqlx::query(include_str!("../sql/compact/jobs/jobs_21.sql"))
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        sqlx::query(include_str!("../sql/compact/jobs/jobs_22.sql"))
            .bind(agent.id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        sqlx::query(include_str!("../sql/compact/jobs/jobs_23.sql"))
            .bind(profile_id)
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let mut detail = json!({"run_id":run_id,"fence_generation":fence});
        if let Some(checkpoint) = &resume_discovery {
            detail["resume_discovery"] = json!(checkpoint.state);
        }
        if ownership_skips {
            detail["ownership_skip_contract"] = json!(1);
        }
        if let Some(contract) = post_skip_contract {
            detail["post_skip_contract"] = json!(contract);
        }
        if covered_posts.is_some() {
            detail["covered_posts_contract"] = json!(1);
        }
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "agent",
                actor_id: &agent.id.to_string(),
                action: "job.claim",
                target_type: "job",
                target_id: Some(&job_id.to_string()),
                detail,
            },
        )
        .await?;
        let mut response = json!({"campaign_id":request.campaign_id,"job_id":job_id,"run_id":run_id,"lease_token":token,"fence_generation":fence,"lease_expires_at":expiry,"job_type":job_type,"browser":browser,"profile":job.get::<Value,_>("profile_snapshot"),"configuration":resolved.agent_envelope(job.get("config_revision_id"),Some(&browser))?,"head_sync":{"generation":generation,"bootstrap_status":bootstrap,"anchors":anchors},"execution_contract":CLIENT_EXECUTION,"scope":{"version":1,"published_at_or_before":cutoff}});
        if let Some(checkpoint) = resume_discovery {
            response["resume_discovery"] = serde_json::to_value(checkpoint)
                .map_err(|_| Error::internal("The discovery checkpoint could not be encoded."))?;
        }
        if ownership_skips {
            response["ownership_skip_contract"] = json!(1);
        }
        if let Some(contract) = post_skip_contract {
            response["post_skip_contract"] = json!(contract);
        }
        if let Some(posts) = covered_posts {
            response["covered_posts"] = json!(posts);
        }
        let typed: ClaimResponse = serde_json::from_value(response.clone())
            .map_err(|_| Error::internal("The accepted claim response is invalid."))?;
        response
            .as_object_mut()
            .ok_or_else(|| Error::internal("The claim response could not be encoded."))?
            .remove("lease_token");
        idempotency::store(&mut transaction, &identity, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(ClaimOutcome::Fresh(Box::new(typed)))
    }
    async fn job_status(&self, job_id: Uuid, agent_id: Uuid) -> Result<JobFinalStatusResponse> {
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let job = sqlx::query(include_str!("../sql/compact/jobs/jobs_24.sql"))
            .bind(agent_id)
            .bind(job_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::not_found("Job does not exist for this client campaign."))?;
        let counts = sqlx::query(include_str!("../sql/compact/jobs/jobs_25.sql"))
            .bind(job_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let state: String = job.get("state");
        let response = JobFinalStatusResponse {
            job_id,
            campaign_id: job.get("campaign_id"),
            state: state.parse()?,
            browser_sealed: job
                .get::<Option<DateTime<Utc>>, _>("browser_sealed_at")
                .is_some(),
            terminal: ["succeeded", "failed", "cancelled"].contains(&state.as_str()),
            processing: ProcessingCounts {
                pending: counts.get("pending"),
                succeeded: counts.get("succeeded"),
                filtered: counts.get("filtered"),
                failed: counts.get("failed"),
                total: counts.get("total"),
            },
        };
        transaction.commit().await.map_err(super::database_error)?;
        Ok(response)
    }
    async fn job_worklist(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobWorklistRequest,
    ) -> Result<JobWorklistResponse> {
        request.validate()?;
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        leases::lock(
            &mut transaction,
            LeaseIdentity {
                job_id,
                agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
            &[],
        )
        .await?;
        let session = sqlx::query(include_str!("../sql/compact/jobs/jobs_26.sql"))
            .bind(job_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::conflict("A worklist requires accepted discovery."))?;
        if session.get::<Uuid, _>("run_id") != request.run_id
            || !(session.get::<bool, _>("discovery_closed")
                || session.get::<bool, _>("reached_end"))
            || session
                .get::<Option<DateTime<Utc>>, _>("browser_sealed_at")
                .is_some()
        {
            return Err(Error::conflict(
                "A worklist requires this run's stable-bottom or closed unsealed discovery.",
            ));
        }
        let post_skips = request.post_skips == Some(true);
        if post_skips && !post_skip_enabled(&mut transaction, job_id, request.run_id).await? {
            return Err(Error::conflict(
                "This run did not negotiate acquisition skips.",
            ));
        }
        let acquisition_skipped: i64 =
            sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_27.sql"))
                .bind(job_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?;
        if !post_skips && acquisition_skipped != 0 {
            return Err(Error::conflict(
                "This worklist requires acquisition skip support.",
            ));
        }
        let ownership_skips = request.ownership_skips == Some(true);
        if ownership_skips
            && !ownership_skip_enabled(&mut transaction, job_id, request.run_id).await?
        {
            return Err(Error::conflict(
                "This run did not negotiate ownership skips.",
            ));
        }
        let counts = sqlx::query(include_str!("../sql/compact/jobs/jobs_28.sql"))
            .bind(job_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let ownership_skipped: i64 = counts.get("ownership_skipped");
        if !ownership_skips && ownership_skipped != 0 {
            return Err(Error::conflict(
                "This worklist requires ownership skip support.",
            ));
        }
        if request.after_post_id > 0 {
            let valid: bool = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_29.sql"))
                .bind(job_id)
                .bind(request.after_post_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            if !valid {
                return Err(Error::conflict(
                    "Worklist cursor does not belong to this job scope.",
                ));
            }
        }
        let rows: Vec<Value> = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_30.sql"))
            .bind(job_id)
            .bind(request.after_post_id)
            .bind(request.limit + 1)
            .bind(ownership_skips)
            .bind(post_skips)
            .fetch_all(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let more = rows.len() > request.limit as usize;
        let posts: Vec<JobWorklistPost> = rows
            .into_iter()
            .take(request.limit as usize)
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|_| Error::conflict("Stored worklist membership is invalid."))
            })
            .collect::<Result<_>>()?;
        let cursor = if more {
            posts.last().map(|post| post.post_id)
        } else {
            None
        };
        let response = JobWorklistResponse {
            job_id,
            run_id: request.run_id,
            fence_generation: request.fence_generation,
            scope_total: counts.get("total"),
            coverage_closed: session.get("discovery_closed"),
            unresolved_count: counts.get("unresolved"),
            ownership_skipped_count: ownership_skips.then_some(ownership_skipped),
            acquisition_skipped_count: post_skips.then_some(acquisition_skipped),
            history_terminal_count: counts.get("history"),
            posts,
            next_after_post_id: cursor,
        };
        transaction.commit().await.map_err(super::database_error)?;
        Ok(response)
    }
    async fn heartbeat_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobHeartbeatRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobHeartbeatResponse>> {
        request.validate()?;
        let digest = job_digest("job.heartbeat", job_id, request)?;
        let identity = MutationIdentity {
            agent_id,
            request_id,
            operation: "job.heartbeat",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &identity, ReplayDecoration::Exact).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        let lease = leases::lock(
            &mut transaction,
            LeaseIdentity {
                job_id,
                agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
            &[],
        )
        .await?;
        let expiry: DateTime<Utc> =
            sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_31.sql"))
                .bind(&request.progress)
                .bind(self.lease_seconds as f64)
                .bind(request.run_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?;
        sqlx::query(include_str!("../sql/compact/jobs/jobs_32.sql"))
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        sqlx::query(include_str!("../sql/compact/jobs/jobs_33.sql"))
            .bind(agent_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let response = JobHeartbeatResponse {
            lease_expires_at: expiry.into(),
            cancel_requested: lease.cancel_requested,
        };
        idempotency::store(&mut transaction, &identity, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
    async fn complete_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobCompleteRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobStatusResponse>> {
        request.validate()?;
        let digest = job_digest("job.browser_seal", job_id, request)?;
        let identity = MutationIdentity {
            agent_id,
            request_id,
            operation: "job.browser_seal",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &identity, ReplayDecoration::Exact).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        let lease = leases::lock_writable(
            &mut transaction,
            LeaseIdentity {
                job_id,
                agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
            &["succeeded"],
        )
        .await?;
        if lease.state == "succeeded" {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Fresh(JobStatusResponse {
                status: "processing".into(),
            }));
        }
        let session = sqlx::query(include_str!("../sql/compact/jobs/jobs_34.sql"))
            .bind(job_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::conflict("Final discovery has not been accepted."))?;
        if session.get::<Uuid, _>("run_id") != request.run_id
            || !session.get::<bool, _>("discovery_closed")
        {
            return Err(Error::conflict("Final discovery has not been accepted."));
        }
        let scan: i64 = session.get("scan_id");
        let unclassified: i64 = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_35.sql"))
            .bind(job_id)
            .bind(scan)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        if unclassified != 0 {
            return Err(Error::conflict("Discovery classification is incomplete."));
        }
        let open: i64 = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_36.sql"))
            .bind(job_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        if open != 0 {
            return Err(Error::conflict(
                "One or more discovered posts are not sealed.",
            ));
        }
        let unacknowledged: i64 =
            sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_37.sql"))
                .bind(job_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?;
        let unresolved: i64 = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_38.sql"))
            .bind(job_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        if unacknowledged != 0 || unresolved != 0 {
            return Err(Error::conflict(
                "One or more photo uploads or receipts remain unresolved.",
            ));
        }
        discovery::restore_retained_scan(&mut transaction, scan).await?;
        sqlx::query(include_str!("../sql/compact/jobs/jobs_39.sql"))
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        sqlx::query(include_str!("../sql/compact/jobs/jobs_40.sql"))
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        sqlx::query(include_str!("../sql/compact/jobs/jobs_41.sql"))
            .bind(&request.summary)
            .bind(request.run_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        sqlx::query(include_str!("../sql/compact/jobs/jobs_42.sql"))
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "agent",
                actor_id: &agent_id.to_string(),
                action: "job.complete",
                target_type: "job",
                target_id: Some(&job_id.to_string()),
                detail: json!({"run_id":request.run_id}),
            },
        )
        .await?;
        let response = JobStatusResponse {
            status: "processing".into(),
        };
        idempotency::store(&mut transaction, &identity, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
    async fn fail_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobFailRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobStatusResponse>> {
        request.validate()?;
        let error_type =
            muselens_core::security::redact_storage_diagnostic(&request.error_type, 128);
        let error_message =
            muselens_core::security::redact_storage_diagnostic(&request.error_message, 4000);
        let digest = job_digest("job.fail", job_id, request)?;
        let identity = MutationIdentity {
            agent_id,
            request_id,
            operation: "job.fail",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &identity, ReplayDecoration::Exact).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        let lease = leases::lock(
            &mut transaction,
            LeaseIdentity {
                job_id,
                agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
            &["failed"],
        )
        .await?;
        if lease.state == "failed" {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Fresh(JobStatusResponse {
                status: "failed".into(),
            }));
        }
        interrupt_scan(
            &mut transaction,
            job_id,
            request.run_id,
            request.fence_generation,
            &error_type,
            &error_message,
        )
        .await?;
        sqlx::query(include_str!("../sql/compact/jobs/jobs_43.sql"))
            .bind(&error_type)
            .bind(&error_message)
            .bind(request.run_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let next = if lease.cancel_requested {
            "cancelled"
        } else if request.retryable {
            "queued"
        } else {
            "failed"
        };
        sqlx::query(include_str!("../sql/compact/jobs/jobs_44.sql"))
            .bind(next)
            .bind(&error_type)
            .bind(&error_message)
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "agent",
                actor_id: &agent_id.to_string(),
                action: "job.fail",
                target_type: "job",
                target_id: Some(&job_id.to_string()),
                detail: json!({"retryable":request.retryable,"error_type":error_type}),
            },
        )
        .await?;
        let response = JobStatusResponse {
            status: next.into(),
        };
        idempotency::store(&mut transaction, &identity, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
    async fn release_job(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &JobReleaseRequest,
        request_id: Uuid,
    ) -> Result<MutationReply<JobStatusResponse>> {
        request.validate()?;
        let reason = muselens_core::security::redact_storage_diagnostic(&request.reason, 4000);
        let digest = job_digest("job.release", job_id, request)?;
        let identity = MutationIdentity {
            agent_id,
            request_id,
            operation: "job.release",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &identity, ReplayDecoration::Exact).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        let lease = leases::lock(
            &mut transaction,
            LeaseIdentity {
                job_id,
                agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
            &["released"],
        )
        .await?;
        if lease.state == "released" {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Fresh(JobStatusResponse {
                status: "released".into(),
            }));
        }
        interrupt_scan(
            &mut transaction,
            job_id,
            request.run_id,
            request.fence_generation,
            "Released",
            &reason,
        )
        .await?;
        sqlx::query(include_str!("../sql/compact/jobs/jobs_45.sql"))
            .bind(&reason)
            .bind(request.run_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let next = if lease.cancel_requested {
            "cancelled"
        } else {
            "queued"
        };
        sqlx::query(include_str!("../sql/compact/jobs/jobs_46.sql"))
            .bind(next)
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "agent",
                actor_id: &agent_id.to_string(),
                action: "job.release",
                target_type: "job",
                target_id: Some(&job_id.to_string()),
                detail: json!({}),
            },
        )
        .await?;
        let response = JobStatusResponse {
            status: next.into(),
        };
        idempotency::store(&mut transaction, &identity, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
    async fn ingest_events(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request: &EventBatchRequest,
    ) -> Result<MutationReply<EventBatchResponse>> {
        request.validate()?;
        let digest = job_digest("job.events", job_id, request)?;
        let identity = MutationIdentity {
            agent_id,
            request_id: request.request_id,
            operation: "job.events",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &identity, ReplayDecoration::Duplicate).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        leases::lock_writable(
            &mut transaction,
            LeaseIdentity {
                job_id,
                agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
            &[],
        )
        .await?;
        for event in &request.events {
            super::json_evidence::validate_size(transaction.as_mut(), &event.payload).await?;
        }
        let mut current: i64 = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_47.sql"))
            .bind(request.run_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        for event in &request.events {
            let payload_hash = canonical::sha256(&event.payload)?;
            if let Some(old) = sqlx::query(include_str!("../sql/compact/jobs/jobs_48.sql"))
                .bind(event.event_id)
                .fetch_optional(&mut *transaction)
                .await
                .map_err(super::database_error)?
                && (old.get::<Uuid, _>("run_id") != request.run_id
                    || old.get::<i64, _>("sequence") != event.sequence
                    || old.get::<String, _>("event_type") != event.event_type
                    || old.get::<String, _>("payload_sha256") != payload_hash)
            {
                return Err(Error::conflict(
                    "Event identity conflicts with accepted history.",
                ));
            }
            if let Some(old) = sqlx::query(include_str!("../sql/compact/jobs/jobs_49.sql"))
                .bind(request.run_id)
                .bind(event.sequence)
                .fetch_optional(&mut *transaction)
                .await
                .map_err(super::database_error)?
            {
                if old.get::<Uuid, _>("event_id") != event.event_id
                    || old.get::<String, _>("event_type") != event.event_type
                    || old.get::<String, _>("payload_sha256") != payload_hash
                {
                    return Err(Error::conflict(
                        "Event sequence conflicts with accepted history.",
                    ));
                }
                current = current.max(event.sequence);
                continue;
            }
            if event.sequence != current + 1 {
                return Err(Error::conflict(
                    "Events must extend accepted sequence contiguously.",
                ));
            }
            sqlx::query(include_str!("../sql/compact/jobs/jobs_50.sql"))
                .bind(request.run_id)
                .bind(event.sequence)
                .bind(event.event_id)
                .bind(&event.event_type)
                .bind(&event.payload)
                .bind(payload_hash)
                .bind(event.occurred_at.utc())
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            current = event.sequence;
        }
        let response = EventBatchResponse {
            accepted_through: request
                .events
                .last()
                .ok_or_else(|| Error::invalid("An event batch must not be empty."))?
                .sequence,
            duplicate: false,
        };
        idempotency::store(&mut transaction, &identity, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
}

/// The claim transaction already holds the global browser scheduling lock.
async fn select_unstarted_batch_job(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    campaign_id: Uuid,
    profile: &str,
) -> Result<bool> {
    let Some(job) = sqlx::query(include_str!("../sql/compact/jobs/jobs_51.sql"))
        .bind(agent_id)
        .bind(profile)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(super::database_error)?
    else {
        return Ok(false);
    };
    let job_id: Uuid = job.try_get("id").map_err(super::database_error)?;
    let source: Uuid = job.try_get("campaign_id").map_err(super::database_error)?;
    let position: i32 = job
        .try_get("campaign_position")
        .map_err(super::database_error)?;
    sqlx::query(include_str!("../sql/compact/jobs/jobs_52.sql"))
        .bind(campaign_id)
        .bind(agent_id)
        .bind(profile)
        .bind(job_id)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    sqlx::query(include_str!("../sql/compact/jobs/jobs_53.sql"))
        .bind(campaign_id)
        .bind(source)
        .bind(job_id)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    sqlx::query(include_str!("../sql/compact/jobs/jobs_54.sql"))
        .bind(campaign_id)
        .bind(job_id)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    record(
        transaction,
        AuditEvent {
            actor_type: "agent",
            actor_id: &agent_id.to_string(),
            action: "job.select_queued_profile",
            target_type: "job",
            target_id: Some(&job_id.to_string()),
            detail: json!({"from_campaign_id": source, "from_position": position, "to_campaign_id": campaign_id}),
        },
    )
    .await?;
    Ok(true)
}

/// End the waiting work of all profiles that are off or were removed.
async fn skip_unavailable(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    campaign_id: Uuid,
) -> Result<()> {
    let ended: Vec<Uuid> =
        sqlx::query_scalar(include_str!("../sql/compact/jobs/skip_unavailable.sql"))
            .fetch_all(&mut **transaction)
            .await
            .map_err(super::database_error)?;
    for job in &ended {
        record(
            transaction,
            AuditEvent {
                actor_type: "agent",
                actor_id: &agent_id.to_string(),
                action: "job.skip_unavailable_profile",
                target_type: "job",
                target_id: Some(&job.to_string()),
                detail: json!({"campaign_id": campaign_id}),
            },
        )
        .await?;
    }
    Ok(())
}
/// Why the job that the app says it still holds stands in the way of another one.
async fn held_job(
    transaction: &mut Transaction<'_, Postgres>,
    request: &ClaimRequest,
) -> Result<Option<String>> {
    let Some(held) = request.capabilities["held_job"]
        .as_str()
        .and_then(|job| Uuid::parse_str(job).ok())
    else {
        return Ok(None);
    };
    sqlx::query_scalar(include_str!("../sql/compact/jobs/held_job.sql"))
        .bind(request.campaign_id)
        .bind(held)
        .fetch_optional(&mut **transaction)
        .await
        .map(Option::flatten)
        .map_err(super::database_error)
}
async fn ensure_campaign(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    request: &ClaimRequest,
) -> Result<bool> {
    if let Some(existing) = sqlx::query(include_str!("../sql/compact/jobs/jobs_55.sql"))
        .bind(request.campaign_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(super::database_error)?
    {
        if existing.get::<Uuid, _>("agent_id") != agent_id
            || existing.get::<Option<String>, _>("profile_username") != request.profile_username
        {
            return Err(Error::conflict(
                "Campaign owner or selector differs from its original request.",
            ));
        }
        return Ok(existing.get::<String, _>("state") == "exhausted");
    }
    if let Some(profile) = request.profile_username.as_deref()
        && request.human_analysis_enabled
        && request.capabilities["queued_profile_selection_contracts"] == json!([1])
        && select_unstarted_batch_job(transaction, agent_id, request.campaign_id, profile).await?
    {
        return Ok(false);
    }
    let revision = sqlx::query(include_str!("../sql/compact/jobs/jobs_56.sql"))
        .fetch_optional(&mut **transaction)
        .await
        .map_err(super::database_error)?
        .ok_or_else(|| {
            Error::conflict("An active configuration is required to create a campaign.")
        })?;
    let config = ValidatedConfiguration::new(revision.get("document"))?;
    if !config.is_current() {
        return Err(Error::lease(
            "processing_upgrade_required",
            "Activate current person-only configuration before creating a new campaign.",
        ));
    }
    if !request.human_analysis_enabled {
        return Err(Error::invalid(
            "Person-only analysis cannot be disabled for new campaigns.",
        ));
    }
    let archives: Vec<String> = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_57.sql"))
        .fetch_all(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    if archives.len() != 1 {
        return Err(Error::conflict(
            "Exactly one healthy server archive is required.",
        ));
    }
    let candidates = sqlx::query(include_str!("../sql/compact/jobs/jobs_59.sql"))
        .bind(&request.profile_username)
        .fetch_all(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    if candidates.is_empty() {
        return Err(if request.profile_username.is_some() {
            Error::not_found("Selected profile is unavailable or disabled.")
        } else {
            Error::conflict("No enabled profile is available for this campaign.")
        });
    }
    let selected_count = i32::try_from(candidates.len())
        .map_err(|_| Error::conflict("Too many enabled profiles for one campaign."))?;
    let ids: Vec<i64> = candidates.iter().map(|row| row.get("id")).collect();
    let busy: std::collections::BTreeSet<i64> =
        sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_60.sql"))
            .bind(&ids)
            .fetch_all(&mut **transaction)
            .await
            .map_err(super::database_error)?
            .into_iter()
            .collect();
    if request.profile_username.is_some() && !busy.is_empty() {
        return Err(claim_conflict(
            request,
            "profile_already_queued",
            "A selected profile already has unfinished work.",
        ));
    }
    let (candidates, skipped): (Vec<_>, Vec<_>) = candidates
        .into_iter()
        .partition(|row| !busy.contains(&row.get::<i64, _>("id")));
    if candidates
        .iter()
        .any(|row| row.get::<Option<String>, _>("folder").is_none())
    {
        return Err(Error::conflict(
            "Every campaign profile requires a destination folder.",
        ));
    }
    let order = if request.profile_username.is_some() {
        ids
    } else {
        let mut profiles = Vec::with_capacity(candidates.len());
        for row in &candidates {
            let resolved = config.merge(&row.get("overrides"))?;
            let date_from = resolved.as_value()["selection"]["date_from"].as_str();
            let synced: Option<String> = row.get("last_successful_sync_at");
            profiles.push(run_order::Candidate {
                id: row.get("id"),
                priority: ProfilePriority::from_weight(row.get("selection_weight")),
                date_from: date_from.map(str::to_owned),
                last_successful_sync: synced
                    .and_then(|at| DateTime::parse_from_rfc3339(&at).ok())
                    .map(|at| at.to_utc()),
            });
        }
        let rescan = config.as_value()["run"]["rescan"] == true;
        run_order::order(transaction, profiles, rescan).await?
    };
    let exhausted = order.is_empty();
    sqlx::query(include_str!("../sql/compact/jobs/jobs_61.sql"))
        .bind(request.campaign_id)
        .bind(agent_id)
        .bind(&request.profile_username)
        .bind(revision.get::<i64, _>("revision_id"))
        .bind(&archives[0])
        .bind(selected_count)
        .bind(exhausted)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    let job_type = if config.as_value()["run"]["rescan"] == true {
        "scan"
    } else {
        "sync"
    };
    for (index, id) in order.iter().enumerate() {
        let candidate = candidates
            .iter()
            .find(|row| row.get::<i64, _>("id") == *id)
            .ok_or_else(|| Error::internal("The selected campaign profile disappeared."))?;
        let overrides: Value = candidate.get("overrides");
        config.merge(&overrides)?;
        let job_id = Uuid::new_v4();
        muselens_core::profiles::validate_folder_component(&candidate.get::<String, _>("folder"))?;
        let profile = json!({"id":id,"username":candidate.get::<String,_>("username"),"folder":candidate.get::<String,_>("folder")});
        sqlx::query(include_str!("../sql/compact/jobs/jobs_62.sql"))
            .bind(job_id)
            .bind(job_type)
            .bind(id)
            .bind(revision.get::<i64, _>("revision_id"))
            .bind(&archives[0])
            .bind(&profile)
            .bind(request.campaign_id)
            .bind((index + 1) as i32)
            .bind(overrides)
            .bind(CLIENT_EXECUTION)
            .execute(&mut **transaction)
            .await
            .map_err(super::database_error)?;
        let membership = sqlx::query(include_str!("../sql/compact/jobs/jobs_63.sql"))
            .bind(request.campaign_id)
            .bind(id)
            .bind((index + 1) as i32)
            .bind(candidate.get::<i64, _>("selection_weight") as i32)
            .bind(profile)
            .bind(job_id)
            .execute(&mut **transaction)
            .await
            .map_err(super::database_error)?
            .rows_affected();
        if membership != 1 {
            return Err(Error::conflict(
                "Campaign membership changed while scheduling.",
            ));
        }
    }
    let actor = agent_id.to_string();
    let campaign = request.campaign_id.to_string();
    record(transaction,AuditEvent{actor_type:"agent",actor_id:&actor,action:"campaign.create",target_type:"campaign",target_id:Some(&campaign),detail:json!({"profile_count":order.len(),"selected_profile_count":selected_count,"profile_username":request.profile_username,"human_analysis_enabled":request.human_analysis_enabled})}).await?;
    // Keep each audit payload within the existing 64 KiB database limit.
    let skipped: Vec<String> = skipped.iter().map(|row| row.get("username")).collect();
    for profiles in skipped.chunks(1_000) {
        record(
            transaction,
            AuditEvent {
                actor_type: "agent",
                actor_id: &actor,
                action: "campaign.skip_unfinished_profiles",
                target_type: "campaign",
                target_id: Some(&campaign),
                detail: json!({"profiles": profiles}),
            },
        )
        .await?;
    }
    Ok(exhausted)
}
async fn interrupt_scan(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
    fence: i64,
    error_type: &str,
    message: &str,
) -> Result<()> {
    sqlx::query(include_str!("../sql/compact/jobs/jobs_64.sql"))
        .bind(error_type)
        .bind(message)
        .bind(job_id)
        .bind(run_id)
        .bind(fence)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    Ok(())
}
pub(crate) async fn expire_leases(transaction: &mut Transaction<'_, Postgres>) -> Result<()> {
    let expired = sqlx::query(include_str!("../sql/compact/jobs/jobs_65.sql"))
        .fetch_all(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    for row in expired {
        settle_expired_lease(
            transaction,
            row.get("job_id"),
            row.get("id"),
            row.get("fence_generation"),
        )
        .await?;
    }
    Ok(())
}

/// Settle only the expired attempt named by an authorized upgrade request.
/// The caller holds the browser scheduling lock and the owning campaign row.
pub(crate) async fn expire_upgrade_lease(
    transaction: &mut Transaction<'_, Postgres>,
    campaign_id: Uuid,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<()> {
    let fence: Option<i64> = sqlx::query_scalar(include_str!("../sql/compact/jobs/jobs_66.sql"))
        .bind(run_id)
        .bind(job_id)
        .bind(campaign_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    if let Some(fence) = fence {
        settle_expired_lease(transaction, job_id, run_id, fence).await?;
    }
    Ok(())
}

async fn settle_expired_lease(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
    fence: i64,
) -> Result<()> {
    interrupt_scan(
        transaction,
        job_id,
        run_id,
        fence,
        "LeaseExpired",
        "Client lease expired.",
    )
    .await?;
    sqlx::query(include_str!("../sql/compact/jobs/jobs_67.sql"))
        .bind(job_id)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    Ok(())
}

fn job_digest<T: Serialize>(operation: &str, job_id: Uuid, request: &T) -> Result<Vec<u8>> {
    let mut value = serde_json::to_value(request)
        .map_err(|_| Error::invalid("The mutation request is invalid."))?;
    value
        .as_object_mut()
        .ok_or_else(|| Error::invalid("The mutation request must be an object."))?
        .insert("job_id".into(), json!(job_id));
    canonical::request_digest(operation, &value)
}

#[cfg(test)]
mod claim_readiness_tests {
    use super::*;

    #[test]
    fn readiness_reasons_are_negotiated_and_closed() {
        let mut request = ClaimRequest::decode(json!({
            "campaign_id":Uuid::new_v4(),"capabilities":{}
        }))
        .unwrap();
        for reason in [
            "claim_archive_unavailable",
            "claim_archive_disabled",
            "claim_profile_unavailable",
            "claim_processing",
            "claim_not_due",
            "claim_paused",
        ] {
            assert_eq!(
                claim_readiness_conflict(&request, reason).code,
                "browser_busy"
            );
            request.capabilities["claim_conflict_reasons"] = json!(true);
            assert_eq!(
                claim_readiness_conflict(&request, reason).code,
                "campaign_waiting"
            );
            request.capabilities["claim_readiness_contracts"] = json!([2, 1]);
            assert_eq!(claim_readiness_conflict(&request, reason).code, reason);
            assert_eq!(
                claim_readiness_conflict(&request, "private_unknown_reason").code,
                "campaign_waiting"
            );
            request.capabilities = json!({});
        }
        request.capabilities = json!({"claim_readiness_contracts":true});
        assert_eq!(
            claim_readiness_conflict(&request, "claim_paused").code,
            "browser_busy"
        );
    }
}
