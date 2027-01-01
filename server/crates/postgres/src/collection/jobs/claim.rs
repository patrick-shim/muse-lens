//! An app asks for its next profile. One short transaction under the scheduling lock finds the
//! job, agrees with the app on how it is done, and opens a fenced attempt.
use super::{JobRepository, campaign, chosen_ones, conflicts::claim_readiness_conflict};
use crate::{
    base::{
        audit::record_job,
        expiry::{BROWSER_LOCK, expire_leases},
        idempotency::{self, MutationIdentity, ReplayDecoration},
        schema::BrowserCapacity,
    },
    collection::{
        archive_checks::{Gate, gate},
        chosen::{ForAll, for_all},
        covered_posts::{ProfileCoverage, known_posts, listed_posts},
        discovery::{self, DiscoveryReclaim},
    },
    database_error,
    photos::uploads,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    base::{
        canonical,
        limits::{ARCHIVE_FOLDER_UNREADABLE, CHECK_AGAIN},
        refusals::Refusal,
        security::{derive_lease_token, hash_token},
    },
    contracts::{Validate, jobs::*},
    photos::{media::CLIENT_EXECUTION, processing::validate_capabilities},
    services::control::{AuthenticatedAgent, ClaimOutcome, ReplayResponse},
    setup::{configuration::ValidatedConfiguration, scheduling::resolve_claim_browser},
};
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
use uuid::Uuid;

pub(super) async fn claim_job(
    repository: &JobRepository,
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
    let mut transaction = repository.pool.begin().await.map_err(database_error)?;
    idempotency::lock_request(&mut transaction, agent.id, request_id).await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(BROWSER_LOCK)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    expire_leases(&mut transaction).await?;
    if let Some(stored) =
        idempotency::load(&mut transaction, &identity, ReplayDecoration::Exact).await?
    {
        let outcome = replayed(stored, &repository.token_key, request_id)?;
        transaction.commit().await.map_err(database_error)?;
        return Ok(outcome);
    }
    campaign::skip_unavailable(&mut transaction, agent.id, request.campaign_id).await?;
    let all = match request.profile_username {
        Some(_) => ForAll::default(),
        None => for_all(&mut transaction).await?,
    };
    let exhausted =
        campaign::ensure_campaign(&mut transaction, agent.id, request, &all.held).await?;
    if request.profile_username.is_none() && !exhausted {
        chosen_ones::sort_out(&mut transaction, agent.id, request, &all).await?;
    }
    // An app never gets another job while it holds one that ended. It looks at that one,
    // lets it go and asks again.
    if let Some(reason) = campaign::held_job(&mut transaction, request).await? {
        transaction.commit().await.map_err(database_error)?;
        return Err(claim_readiness_conflict(&reason));
    }
    if exhausted {
        return no_work(transaction, &identity).await;
    }
    // BROWSER_LOCK serializes this short admission transaction. Partial
    // unique indexes also enforce capacity and ownership at commit.
    let slot = free_slot(&mut transaction, agent.id, repository.capacity).await?;
    let Some(job) = next_job(&mut transaction, agent.id, request).await? else {
        return no_work(transaction, &identity).await;
    };
    if job.get::<String, _>("execution_contract") != CLIENT_EXECUTION {
        return Err(Error::refused(
            Refusal::JobOld,
            "The job execution contract is not current.",
        )
        .with_code("conflict"));
    }
    let job_id: Uuid = job.get("id");
    let profile_id: i64 = job.try_get("profile_id").map_err(database_error)?;
    let job_type: String = job.get("job_type");
    let configuration = ValidatedConfiguration::new(job.get("config_document"))?
        .merge(&job.get::<Value, _>("config_overrides_snapshot"))?;
    // An app that collects its profiles in turn takes a share of one at each visit. One that
    // collects all of them, or one of before, takes everything as ever.
    let visit = job_type == "sync"
        && request.profile_username.is_some()
        && request.capabilities["visit_contracts"]
            .as_array()
            .is_some_and(|known| known.contains(&json!(1)));
    let configuration = if visit {
        configuration.for_a_visit()
    } else {
        configuration
    };
    let browser = browser(agent, request, &configuration)?;
    if repository.archive_check {
        let reason = match gate(&mut transaction, job_id, profile_id).await? {
            Gate::Open => None,
            Gate::Wait => Some("claim_processing"),
            Gate::Failed => Some("claim_archive_unavailable"),
        };
        if let Some(reason) = reason {
            transaction.commit().await.map_err(database_error)?;
            return Err(claim_readiness_conflict(reason));
        }
    }
    sqlx::query(include_str!("../../../sql/compact/jobs/start_job.sql"))
        .bind(job_id)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    let list = KnownList::load(&mut transaction, &configuration, profile_id).await?;
    let run_id = Uuid::new_v4();
    let token = derive_lease_token(&repository.token_key, run_id, request_id);
    let storage = json!({
        "location_key": job.get::<String, _>("storage_location_key"),
        "archive_uuid": job.get::<Uuid, _>("archive_uuid"),
    });
    let cutoff: DateTime<Utc> =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_18.sql"))
            .bind(job_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(database_error)?;
    let counters = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_19.sql"))
        .bind(job_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(database_error)?;
    let attempt = i32::try_from(counters.get::<i64, _>("attempt"))
        .map_err(|_| Error::broken("The browser attempt limit has been reached."))?;
    let fence: i64 = counters.get("fence");
    let expiry: DateTime<Utc> =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_20.sql"))
            .bind(run_id)
            .bind(job_id)
            .bind(attempt)
            .bind(agent.id)
            .bind(&browser)
            .bind(configuration.as_value())
            .bind(canonical::sha256(configuration.as_value())?)
            .bind(&storage)
            .bind(fence)
            .bind(hash_token(&token))
            .bind(repository.lease_seconds as f64)
            .bind(slot)
            .fetch_one(&mut *transaction)
            .await
            .map_err(database_error)?;
    uploads::forget_cut_off(&mut transaction, job_id, run_id).await?;
    let resume_discovery = discovery::reclaim_checkpoint(
        &mut transaction,
        DiscoveryReclaim {
            job_id,
            run_id,
            agent_id: agent.id,
            fence,
            browser: &browser,
            job_type: &job_type,
            cutoff,
            configuration: &configuration,
            storage: &storage,
        },
    )
    .await?;
    lease_to(&mut transaction, agent.id, job_id, profile_id).await?;
    let mut detail = json!({"run_id": run_id, "fence_generation": fence});
    write_agreed(&mut detail);
    if let Some(checkpoint) = &resume_discovery {
        detail["resume_discovery"] = json!(checkpoint.state);
    }
    detail["covered_posts_contract"] = json!(1);
    // Only an app that says so leaves a list open, and only at a visit that reads all of it. What is
    // new since a list that was read to its end is known by the end of its scan.
    let leaves_lists = visit
        && list.bootstrap != "ready"
        && request.capabilities["left_list_contracts"]
            .as_array()
            .is_some_and(|known| known.contains(&json!(1)));
    let listed_posts = if leaves_lists {
        listed_posts(&mut transaction, profile_id).await?
    } else {
        0
    };
    if visit {
        detail["visit_contract"] = json!(1);
    }
    if leaves_lists {
        detail["left_list_contract"] = json!(1);
    }
    record_job(&mut transaction, agent.id, "job.claim", job_id, detail).await?;
    let mut response = json!({
        "campaign_id": request.campaign_id,
        "job_id": job_id,
        "run_id": run_id,
        "lease_token": token,
        "fence_generation": fence,
        "lease_expires_at": expiry,
        "job_type": job_type,
        "browser": browser,
        "profile": job.get::<Value, _>("profile_snapshot"),
        "configuration": configuration
            .agent_envelope(job.get("config_revision_id"), Some(&browser))?,
        "head_sync": {
            "generation": list.generation,
            "bootstrap_status": list.bootstrap,
            "anchors": [],
        },
        "execution_contract": CLIENT_EXECUTION,
        "scope": {"version": 1, "published_at_or_before": cutoff},
    });
    write_agreed(&mut response);
    if visit {
        response["visit_contract"] = json!(1);
    }
    if leaves_lists {
        response["left_list_contract"] = json!(1);
        response["listed_posts"] = json!(listed_posts);
    }
    if let Some(checkpoint) = resume_discovery {
        response["resume_discovery"] = serde_json::to_value(checkpoint)
            .map_err(|_| Error::internal("The discovery checkpoint could not be encoded."))?;
    }
    response["covered_posts"] = json!(list.covered_posts);
    response["known_posts"] = json!(list.known_posts);
    keep(transaction, &identity, response).await
}

/// The answer of a new claim, kept for the same request in the transaction of the claim.
async fn keep(
    mut transaction: Transaction<'_, Postgres>,
    identity: &MutationIdentity<'_>,
    mut response: Value,
) -> Result<ClaimOutcome> {
    let read = serde_json::from_value(response.clone()).map_err(|_| {
        Error::invalid("The claim response cannot be read.")
            .at_misfit("ClaimResponse:unread".into(), true)
    });
    let checked = read.and_then(|typed: ClaimResponse| typed.validate().map(|()| typed));
    let typed = idempotency::fits(checked, Refusal::RecordBroken)?;
    // The kept answer has no token. A repeated request derives the same one again.
    response
        .as_object_mut()
        .ok_or_else(|| Error::internal("The claim response could not be encoded."))?
        .remove("lease_token");
    idempotency::store(&mut transaction, identity, 200, &response).await?;
    transaction.commit().await.map_err(database_error)?;
    Ok(ClaimOutcome::Fresh(Box::new(typed)))
}

/// The answer that this same request got before.
fn replayed(
    mut stored: ReplayResponse,
    token_key: &[u8],
    request_id: Uuid,
) -> Result<ClaimOutcome> {
    if stored.body["no_work"] == true {
        return Ok(ClaimOutcome::NoWork);
    }
    let run = stored.body["run_id"]
        .as_str()
        .and_then(|run| Uuid::parse_str(run).ok())
        .ok_or_else(|| Error::broken("Stored claim identity is invalid."))?;
    stored.body["lease_token"] = json!(derive_lease_token(token_key, run, request_id));
    Ok(ClaimOutcome::Replayed(stored))
}

async fn no_work(
    mut transaction: Transaction<'_, Postgres>,
    identity: &MutationIdentity<'_>,
) -> Result<ClaimOutcome> {
    idempotency::store(&mut transaction, identity, 204, &json!({"no_work": true})).await?;
    transaction.commit().await.map_err(database_error)?;
    Ok(ClaimOutcome::NoWork)
}

async fn free_slot(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    capacity: BrowserCapacity,
) -> Result<i16> {
    sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_09.sql"))
        .bind(agent_id)
        .bind(match capacity {
            BrowserCapacity::Shared => 1_i32,
            BrowserCapacity::Dedicated => 3_i32,
        })
        .fetch_optional(&mut **transaction)
        .await
        .map_err(database_error)?
        .ok_or_else(|| {
            Error::refused(
                Refusal::PlacesTaken,
                "This client is already running or all download slots are in use.",
            )
        })
}

/// The first profile that can start, an error while one of them has to wait, or nothing when
/// the campaign is done.
async fn next_job(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    request: &ClaimRequest,
) -> Result<Option<PgRow>> {
    sqlx::query(include_str!(
        "../../../sql/compact/jobs/refresh_unstarted.sql"
    ))
    .bind(request.campaign_id)
    .execute(&mut **transaction)
    .await
    .map_err(database_error)?;
    let job = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_10.sql"))
        .bind(agent_id)
        .bind(request.campaign_id)
        .bind(ARCHIVE_FOLDER_UNREADABLE)
        .bind(CHECK_AGAIN.as_secs_f64())
        .fetch_optional(&mut **transaction)
        .await
        .map_err(database_error)?;
    if job.is_some() {
        return Ok(job);
    }
    let waits: Option<String> =
        sqlx::query_scalar(include_str!("../../../sql/compact/jobs/jobs_11.sql"))
            .bind(request.campaign_id)
            .bind(ARCHIVE_FOLDER_UNREADABLE)
            .bind(CHECK_AGAIN.as_secs_f64())
            .fetch_optional(&mut **transaction)
            .await
            .map_err(database_error)?;
    if let Some(reason) = waits {
        return Err(claim_readiness_conflict(&reason));
    }
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_12.sql"))
        .bind(request.campaign_id)
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
    Ok(None)
}

/// The browser that this app works with, once it is known to analyse photos as the job asks.
fn browser(
    agent: &AuthenticatedAgent,
    request: &ClaimRequest,
    configuration: &ValidatedConfiguration,
) -> Result<String> {
    let policy = configuration.analysis_policy()?;
    if policy.validate_supported().is_err() {
        return Err(Error::refused(
            Refusal::JobOld,
            "Upgrade this preserved campaign to person-only processing before resuming.",
        ));
    }
    validate_capabilities(&request.capabilities, &policy)?;
    validate_capabilities(&agent.capabilities, &policy)?;
    resolve_claim_browser(
        &agent.os_name,
        configuration.as_value()["browser"]["provider"]
            .as_str()
            .unwrap_or_default(),
        request.browser_preference.as_str(),
        &agent.capabilities,
        &request.capabilities,
    )
}

/// What every app of today does with skipped posts and with a list that it has not read to the
/// end. The record of the claim and its answer say it for the server and the apps up to 0.00.70,
/// which decide by it.
fn write_agreed(value: &mut Value) {
    value["ownership_skip_contract"] = json!(1);
    value["post_skip_contract"] = json!(2);
    value["open_list_contract"] = json!(1);
}

/// What is known about the profile's list: how often it was read to the end, and whether a new
/// reading may stop at posts that are known already.
struct KnownList {
    generation: i64,
    bootstrap: &'static str,
    covered_posts: Vec<String>,
    known_posts: Vec<String>,
}
impl KnownList {
    async fn load(
        transaction: &mut Transaction<'_, Postgres>,
        configuration: &ValidatedConfiguration,
        profile_id: i64,
    ) -> Result<Self> {
        let known = sqlx::query(include_str!("../../../sql/compact/jobs/jobs_16.sql"))
            .bind(profile_id)
            .fetch_optional(&mut **transaction)
            .await
            .map_err(database_error)?;
        let generation = known.map_or(0, |known| known.get("anchor_generation"));
        let date_from = configuration.as_value()["selection"]["date_from"].as_str();
        let coverage = ProfileCoverage::load(transaction, profile_id, date_from).await?;
        let bootstrap = if coverage.full_pass_owed {
            "partial"
        } else {
            "ready"
        };
        let covered_posts = coverage.claim_posts();
        let known_posts = known_posts(transaction, profile_id).await?;
        Ok(Self {
            generation,
            bootstrap,
            covered_posts,
            known_posts,
        })
    }
}

async fn lease_to(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    job_id: Uuid,
    profile_id: i64,
) -> Result<()> {
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_21.sql"))
        .bind(job_id)
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_22.sql"))
        .bind(agent_id)
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
    sqlx::query(include_str!("../../../sql/compact/jobs/jobs_23.sql"))
        .bind(profile_id)
        .bind(job_id)
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
    Ok(())
}
