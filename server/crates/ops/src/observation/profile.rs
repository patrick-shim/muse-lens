//! One profile, read in a single read-only snapshot.
use super::*;

pub(super) async fn snapshot(
    pool: &PgPool,
    archive_uuid: Uuid,
    profile: &str,
    campaign: Option<Uuid>,
) -> Result<(ProfileObservation, Vec<archive::ArchiveCandidate>)> {
    probes::verify_compact_role_on(pool, DatabaseRole::Backup).await?;
    let mut tx = pool.begin().await.map_err(database_failure)?;
    read_only(&mut tx).await?;
    let profiles = sqlx::query(include_str!(
        "../../../../operations/sql/observation/compact/profile.sql"
    ))
    .bind(profile)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_failure)?;
    if profiles.len() != 1 {
        return Err(Error::not_found(
            "Exactly one configured profile is required for observation.",
        ));
    }
    let row = &profiles[0];
    let profile_id: i64 = row.try_get("id").map_err(database_failure)?;
    let folder: String = row.try_get("folder").map_err(database_failure)?;
    validate_folder_component(&folder)?;
    let revision: i64 = row.try_get("revision_id").map_err(database_failure)?;
    let effective_policy = policy(
        row.try_get("document").map_err(database_failure)?,
        &row.try_get::<String, _>("document_sha256")
            .map_err(database_failure)?,
        &row.try_get::<Value, _>("overrides")
            .map_err(database_failure)?,
        revision,
    )?;
    let locations:Vec<String>=sqlx::query_scalar("SELECT location_key FROM library.storage_roots WHERE archive_uuid=$1 AND enabled AND verification_status='healthy' ORDER BY location_key LIMIT 2")
        .bind(archive_uuid).fetch_all(&mut *tx).await.map_err(database_failure)?;
    if locations.len() != 1 {
        return Err(Error::conflict(
            "Exactly one matching healthy archive binding is required.",
        ));
    }
    let mut profile_counts = counts(
        sqlx::query_scalar(include_str!(
            "../../../../operations/sql/observation/compact/counts.sql"
        ))
        .bind(profile_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_failure)?,
    )
    .map_err(|_| stage_failure(ObservationStage::ProfileCounts))?;
    let posts = facts(
        &mut tx,
        include_str!("../../../../operations/sql/observation/compact/posts.sql"),
        profile_id,
    )
    .await?;
    let assets = facts(
        &mut tx,
        include_str!("../../../../operations/sql/observation/compact/assets.sql"),
        profile_id,
    )
    .await?;
    let versions = facts(
        &mut tx,
        include_str!("../../../../operations/sql/observation/compact/versions.sql"),
        profile_id,
    )
    .await?;
    let (instances, links) = retained_instances(&mut tx, profile_id, &mut profile_counts).await?;
    let candidates = archive_candidates(instances, &locations[0], &mut profile_counts)?;
    let campaign = if let Some(id) = campaign {
        Some(
            observe_campaign(
                &mut tx,
                id,
                profile_id,
                profile,
                archive_uuid,
                &locations[0],
                &candidates
                    .iter()
                    .map(|candidate| candidate.file_instance_id)
                    .collect::<Vec<_>>(),
            )
            .await?,
        )
    } else {
        None
    };
    let result = ProfileObservation {
        profile: profile.to_owned(),
        enabled: row.try_get("enabled").map_err(database_failure)?,
        managed: row.try_get("managed").map_err(database_failure)?,
        archived: row.try_get("archived").map_err(database_failure)?,
        destination_sha256: canonical::sha256(&folder)?,
        snapshot_read_only: true,
        database_identity_verified: true,
        effective_policy,
        counts: profile_counts,
        post_identity_sha256: canonical::sha256(&posts)?,
        slide_identity_sha256: canonical::sha256(&assets)?,
        file_version_identity_sha256: canonical::sha256(&versions)?,
        retained_link_identity_sha256: canonical::sha256(&links)?,
        campaign,
        archive: None,
    };
    tx.rollback().await.map_err(database_failure)?;
    Ok((result, candidates))
}

async fn read_only(tx: &mut Transaction<'_, Postgres>) -> Result<()> {
    for setting in [
        "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY",
        "SET LOCAL statement_timeout='20s'",
        "SET LOCAL lock_timeout='3s'",
        "SET LOCAL idle_in_transaction_session_timeout='30s'",
    ] {
        sqlx::query(setting)
            .execute(&mut **tx)
            .await
            .map_err(database_failure)?;
    }
    Ok(())
}

/// All rows of one kind for a profile. One row too many is a refusal, never a shorter proof.
async fn facts(
    tx: &mut Transaction<'_, Postgres>,
    sql: &'static str,
    profile_id: i64,
) -> Result<Vec<Value>> {
    let rows: Vec<Value> = sqlx::query_scalar(sql)
        .bind(profile_id)
        .bind(i64::try_from(MAX_ROWS + 1).map_err(|_| metadata_failure())?)
        .fetch_all(&mut **tx)
        .await
        .map_err(database_failure)?;
    bounded(rows.len(), MAX_ROWS)?;
    Ok(rows)
}
