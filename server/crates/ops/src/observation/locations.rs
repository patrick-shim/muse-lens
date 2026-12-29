//! Aggregate exception report only. Never convert an alternative into a primary proof.
use super::{
    MAX_ROWS,
    archive::{self, ArchiveCandidate},
    database_failure, metadata_failure,
};
use crate::{base::config::DeploymentSettings, readiness::probes};
use muselens_core::{Error, Result, photos::media::ByteIdentity};
use muselens_postgres::base::connection::DatabaseRole;
use sqlx::Row;
use std::{collections::BTreeMap, path::Path};
use uuid::Uuid;

#[derive(Default, serde::Serialize)]
pub struct LocationReport {
    pub retained: u64,
    pub catalog_verified: u64,
    pub changed_paths: u64,
    pub alternate_only: u64,
    pub unresolved: u64,
}
struct Candidate {
    primary: bool,
    file: ArchiveCandidate,
}

fn verify_paths(
    root: &Path,
    uuid: Uuid,
    work: BTreeMap<Uuid, Vec<Candidate>>,
) -> Result<LocationReport> {
    let mut report = LocationReport::default();
    archive::verify(root, uuid, &[])?;
    for candidates in work.values() {
        report.retained += 1;
        let found = candidates
            .iter()
            .find(|c| archive::verify(root, uuid, std::slice::from_ref(&c.file)).is_ok());
        match found {
            Some(c) if c.primary => report.catalog_verified += 1,
            Some(_) => report.alternate_only += 1,
            None => report.unresolved += 1,
        }
    }
    archive::verify(root, uuid, &[])?;
    Ok(report)
}

pub async fn verify_job_locations(
    settings: &DeploymentSettings,
    job: Uuid,
) -> Result<LocationReport> {
    if job.is_nil() {
        return Err(Error::invalid("A job identifier is required."));
    }
    let pool = probes::pool(settings, DatabaseRole::Backup).await?;
    probes::verify_compact_role_on(&pool, DatabaseRole::Backup).await?;
    let mut tx = pool.begin().await.map_err(database_failure)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(database_failure)?;
    sqlx::query("SET LOCAL statement_timeout='30s'")
        .execute(&mut *tx)
        .await
        .map_err(database_failure)?;
    let uuid = settings.archive_uuid;
    let rows = sqlx::query(include_str!(
        "../../../../operations/sql/observation/compact/receipt_paths.sql"
    ))
    .bind(job)
    .bind(uuid)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_failure)?;
    tx.commit().await.map_err(database_failure)?;
    pool.close().await;
    if rows.is_empty() || rows.len() > MAX_ROWS {
        return Err(Error::invalid(
            "No retained receipts or verification limit exceeded.",
        ));
    }
    let mut changed = std::collections::BTreeSet::new();
    let mut work: BTreeMap<Uuid, Vec<Candidate>> = BTreeMap::new();
    for row in rows {
        if row
            .try_get::<bool, _>("path_changed")
            .map_err(|_| metadata_failure())?
        {
            changed.insert(
                row.try_get::<Uuid, _>("receipt")
                    .map_err(|_| metadata_failure())?,
            );
        }
        let list = work
            .entry(row.try_get("receipt").map_err(|_| metadata_failure())?)
            .or_default();
        let (Ok(id), Ok(dir), Ok(name)) = (
            row.try_get::<i64, _>("location"),
            row.try_get::<String, _>("relative_directory"),
            row.try_get::<String, _>("filename"),
        ) else {
            continue;
        };
        let primary = row
            .try_get::<i64, _>("catalog_id")
            .map_err(|_| metadata_failure())?
            == id;
        list.push(Candidate {
            primary,
            file: ArchiveCandidate {
                file_instance_id: id,
                relative_directory: dir,
                filename: name,
                identity: ByteIdentity {
                    byte_size: row
                        .try_get::<i64, _>("byte_size")
                        .map_err(|_| metadata_failure())?
                        .try_into()
                        .map_err(|_| Error::invalid("Invalid size."))?,
                    sha256: row.try_get("sha256").map_err(|_| metadata_failure())?,
                    sha512: row.try_get("sha512").map_err(|_| metadata_failure())?,
                    blake3: row.try_get("blake3").map_err(|_| metadata_failure())?,
                },
            },
        });
    }
    let root = settings.archive_path.clone();
    tokio::task::spawn_blocking(move || {
        let mut report = verify_paths(&root, uuid, work)?;
        report.changed_paths = changed.len() as u64;
        Ok(report)
    })
    .await
    .map_err(|_| Error::unavailable("Location verification interrupted."))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn distinguishes_verified_alternate_and_missing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let uuid = Uuid::new_v4();
        fs::write(root.join(".instagram-archive-id"), uuid.to_string()).unwrap();
        fs::create_dir(root.join("사진")).unwrap();
        fs::write(root.join("사진/photo.jpg"), b"saved").unwrap();
        let candidate = |primary, name: &str| Candidate {
            primary,
            file: ArchiveCandidate {
                file_instance_id: 1,
                relative_directory: "사진".to_string(),
                filename: name.to_string(),
                identity: muselens_media::base::bytes::hash_bytes(b"saved").unwrap(),
            },
        };
        let work = BTreeMap::from([
            (Uuid::new_v4(), vec![candidate(true, "photo.jpg")]),
            (
                Uuid::new_v4(),
                vec![candidate(true, "absent"), candidate(false, "photo.jpg")],
            ),
            (Uuid::new_v4(), vec![candidate(true, "missing")]),
            (Uuid::new_v4(), vec![]),
        ]);
        let r = verify_paths(&root, uuid, work).unwrap();
        assert_eq!(
            (
                r.retained,
                r.catalog_verified,
                r.alternate_only,
                r.unresolved
            ),
            (4, 1, 1, 2)
        );
        assert!(verify_paths(&root, Uuid::new_v4(), BTreeMap::new()).is_err());
    }
}
