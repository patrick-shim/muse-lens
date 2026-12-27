//! Read-only deployment and least-privilege gates using protected role connections.

use std::{ffi::OsString, path::Path};

use scrapper_core::{Error, Result};
use scrapper_postgres::connection::{DatabaseRole, connect_pool, read_protected_text};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Row, Transaction};

use crate::{config::DeploymentSettings, filesystem::Directory, process};

const BACKUP_PROBE: &str = include_str!("../../../operations/sql/backup_privileges.sql");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveWork {
    pub client_leases: i64,
    pub publication_tasks: i64,
    pub verification_tasks: i64,
    pub active_uploads: i64,
}

impl ActiveWork {
    pub fn ensure_idle(self) -> Result<()> {
        let counts = [
            self.client_leases,
            self.publication_tasks,
            self.verification_tasks,
            self.active_uploads,
        ];
        if counts.iter().any(|count| *count < 0) {
            return Err(Error::unavailable(
                "The active-work probe returned invalid counts.",
            ));
        }
        if counts.iter().any(|count| *count != 0) {
            return Err(Error::conflict(
                "Active client or accepted worker work blocks deployment.",
            ));
        }
        Ok(())
    }
}

pub async fn pool(settings: &DeploymentSettings, role: DatabaseRole) -> Result<PgPool> {
    let config = settings.database(role)?;
    let pool = connect_pool(&config, 2).await?;
    let row = sqlx::query("SELECT host(inet_server_addr()) AS address,inet_server_port() AS port")
        .fetch_one(&pool)
        .await
        .map_err(|_| Error::unavailable("The database endpoint identity could not be verified."))?;
    if row.get::<String, _>("address") != settings.postgres_address.to_string()
        || row.get::<i32, _>("port") != i32::from(settings.postgres_policy.port)
    {
        pool.close().await;
        return Err(Error::invalid(
            "The database connection reached an unexpected endpoint.",
        ));
    }
    Ok(pool)
}

pub(crate) use scrapper_postgres::schema::COMPACT_MARKERS;
const COMPACT_TABLES: &[&str] = &[
    "campaigns",
    "captions",
    "clients",
    "events",
    "job_posts",
    "job_runs",
    "jobs",
    "photo_hashes",
    "photo_links",
    "photo_locations",
    "photos",
    "post_photos",
    "posts",
    "processing_tasks",
    "profiles",
    "receipts",
    "settings",
    "storage_roots",
];
const COMPACT_ACTIVE_WORK: &str = "SELECT
 EXISTS(SELECT FROM library.processing_tasks WHERE kind='caption' AND state='leased' AND lease_expires_at>transaction_timestamp()) AS caption_busy,
 (SELECT count(*) FROM library.job_runs WHERE state IN ('leased','running') AND lease_expires_at>transaction_timestamp()) AS client_leases,
 (SELECT count(*) FROM library.processing_tasks WHERE (kind='publish' AND state IN ('queued','leased','processing','publishing','retry_wait')) OR (kind='move' AND state='processing')) AS publication_tasks,
 (SELECT count(*) FROM library.processing_tasks WHERE kind='verify' AND state IN ('queued','processing','retry_wait')) AS verification_tasks,
 (SELECT count(*) FROM library.processing_tasks upload JOIN library.job_runs run ON run.id=upload.run_id WHERE upload.kind='upload' AND upload.state='uploading' AND run.state IN ('leased','running') AND run.lease_expires_at>transaction_timestamp()) AS active_uploads";
fn validate_compact_work_inventory(tables: &[String], predecessor_present: bool) -> Result<()> {
    if predecessor_present
        || tables
            .iter()
            .map(String::as_str)
            .ne(COMPACT_TABLES.iter().copied())
    {
        return Err(Error::conflict(
            "Mixed or incomplete compact schema blocks deployment.",
        ));
    }
    Ok(())
}

pub async fn active_work_on(pool: &PgPool) -> Result<ActiveWork> {
    let mut transaction = pool
        .begin()
        .await
        .map_err(|_| Error::unavailable("The active-work snapshot could not be opened."))?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *transaction)
        .await
        .map_err(|_| Error::unavailable("The active-work snapshot could not be made read-only."))?;
    sqlx::query("SET LOCAL statement_timeout='10s'")
        .execute(&mut *transaction)
        .await
        .map_err(|_| Error::unavailable("The active-work query bound could not be installed."))?;
    let compact: bool = sqlx::query_scalar(COMPACT_MARKERS)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| Error::unavailable("The compact schema inventory could not be inspected."))?;
    if !compact {
        return Err(Error::conflict(
            "Deployment work requires the dedicated database.",
        ));
    }
    let tables: Vec<String> = sqlx::query_scalar("SELECT relname::text FROM pg_class JOIN pg_namespace n ON n.oid=relnamespace WHERE n.nspname='library' AND relkind IN ('r','p','f') ORDER BY relname::text COLLATE \"C\"")
        .fetch_all(&mut *transaction).await.map_err(|_| Error::unavailable("The compact work inventory could not be read."))?;
    let predecessor_present: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname IN ('instagram_control','instagram_ingest','media_catalog')) OR EXISTS(SELECT FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname IN ('instagram_control','instagram_ingest','media_catalog'))")
        .fetch_one(&mut *transaction).await.map_err(|_| Error::unavailable("Mixed-schema verification failed."))?;
    validate_compact_work_inventory(&tables, predecessor_present)?;
    let row = sqlx::query(COMPACT_ACTIVE_WORK)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| {
            Error::unavailable("Compact active-work verification failed; deployment is blocked.")
        })?;
    if row.get::<bool, _>("caption_busy") {
        return Err(Error::conflict("An active caption task blocks deployment."));
    }
    let result = ActiveWork {
        client_leases: row.get("client_leases"),
        publication_tasks: row.get("publication_tasks"),
        verification_tasks: row.get("verification_tasks"),
        active_uploads: row.get("active_uploads"),
    };
    transaction
        .rollback()
        .await
        .map_err(|_| Error::unavailable("The active-work snapshot could not be closed."))?;
    Ok(result)
}

pub async fn ensure_idle(settings: &DeploymentSettings) -> Result<ActiveWork> {
    let pool = pool(settings, DatabaseRole::Runtime).await?;
    let result = active_work_on(&pool).await;
    pool.close().await;
    let result = result?;
    result.ensure_idle()?;
    Ok(result)
}

/// Validate the exact preprovisioned compact family without upgrading it.
pub(crate) async fn verify_compact_identity(tx: &mut Transaction<'_, Postgres>) -> Result<()> {
    sqlx::query("SET LOCAL statement_timeout='30s'")
        .execute(&mut **tx)
        .await
        .map_err(|_| Error::unavailable("Compact identity query bound failed."))?;
    sqlx::query("SET LOCAL search_path=pg_catalog")
        .execute(&mut **tx)
        .await
        .map_err(|_| Error::unavailable("Compact identity setup failed."))?;
    let dedicated: bool = sqlx::query_scalar("SELECT current_database()='instagram_scrapper_db' AND current_setting('server_version_num')::int/10000=18 AND current_setting('server_encoding')='UTF8' AND NOT pg_is_in_recovery() AND NOT EXISTS(SELECT FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname NOT IN ('library','pg_catalog','information_schema') AND n.nspname NOT LIKE 'pg_%')")
        .fetch_one(&mut **tx).await.map_err(|_| Error::unavailable("Compact database identity could not be read."))?;
    let digest: String =
        sqlx::query_scalar(include_str!("../../postgres/sql/compact/identity.sql"))
            .fetch_one(&mut **tx)
            .await
            .map_err(|_| Error::unavailable("Compact catalog identity could not be read."))?;
    if !dedicated || digest != compact_digest() {
        return Err(Error::conflict(
            "The compact database differs from this build.",
        ));
    }
    let admitted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM library.settings WHERE id=-3 AND category='deployment' AND name='schema' AND active AND revision_no=1 AND document->>'sha256'=$1) AND NOT EXISTS(SELECT FROM library.storage_roots WHERE scanner_source_id IS NOT NULL OR scanner_relative_prefix IS NOT NULL)")
        .bind(compact_digest()).fetch_one(&mut **tx).await.map_err(|_| Error::unavailable("Compact deployment identity could not be read."))?;
    if !admitted {
        return Err(Error::conflict(
            "Compact deployment identity or standalone storage is invalid.",
        ));
    }
    Ok(())
}

pub(crate) fn compact_digest() -> &'static str {
    include_str!("../../postgres/sql/compact/identity.sha256").trim()
}

pub async fn verify_compact_role_on(pool: &PgPool, role: DatabaseRole) -> Result<()> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| Error::unavailable("Compact role snapshot failed."))?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(|_| Error::unavailable("Compact role snapshot could not be protected."))?;
    verify_compact_identity(&mut tx).await?;
    let identity: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| Error::unavailable("Compact role identity could not be read."))?;
    if identity != role.name() {
        return Err(Error::conflict(
            "The compact connection uses an unexpected role.",
        ));
    }
    let accepted = match role {
        DatabaseRole::Runtime => sqlx::query_scalar::<_, bool>(include_str!("../../postgres/sql/compact/runtime_access.sql"))
            .fetch_one(&mut *tx).await.map_err(|_| Error::unavailable("Compact runtime privilege proof failed."))?,
        DatabaseRole::Backup => sqlx::query_scalar::<_, String>(BACKUP_PROBE)
            .fetch_one(&mut *tx).await.map_err(|_| Error::unavailable("Compact backup privilege proof failed."))? == "backup-matrix-ok",
        DatabaseRole::Schema => sqlx::query_scalar::<_, bool>("SELECT current_user='instagram_migration' AND NOT EXISTS(SELECT FROM pg_roles WHERE rolname=current_user AND (rolsuper OR rolcreaterole OR rolcreatedb OR rolreplication OR rolbypassrls)) AND NOT EXISTS(SELECT FROM pg_auth_members WHERE member=current_user::regrole OR roleid=current_user::regrole) AND has_database_privilege(current_database(),'CONNECT') AND has_database_privilege(current_database(),'CREATE') AND NOT has_database_privilege(current_database(),'TEMPORARY,CONNECT WITH GRANT OPTION,CREATE WITH GRANT OPTION') AND (SELECT nspowner=current_user::regrole FROM pg_namespace WHERE nspname='library') AND NOT EXISTS(SELECT FROM pg_class WHERE relnamespace='library'::regnamespace AND relowner<>current_user::regrole) AND NOT EXISTS(SELECT FROM pg_proc WHERE pronamespace='library'::regnamespace AND (proowner<>current_user::regrole OR prosecdef)) AND NOT EXISTS(SELECT FROM pg_type WHERE typnamespace='library'::regnamespace AND typowner<>current_user::regrole)")
            .fetch_one(&mut *tx).await.map_err(|_| Error::unavailable("Compact migration ownership proof failed."))?,
    };
    tx.rollback()
        .await
        .map_err(|_| Error::unavailable("Compact role snapshot could not be closed."))?;
    if !accepted {
        return Err(Error::conflict("Unexpected compact role permissions."));
    }
    Ok(())
}

pub async fn verify_backup_role(pool: &PgPool) -> Result<()> {
    let observed: String = sqlx::query_scalar(BACKUP_PROBE)
        .fetch_one(pool)
        .await
        .map_err(|_| Error::unavailable("The backup privilege proof failed."))?;
    if observed != "backup-matrix-ok" {
        return Err(Error::conflict(
            "The backup role does not satisfy its exact privilege matrix.",
        ));
    }
    Ok(())
}

pub fn postgres_client_arguments(
    settings: &DeploymentSettings,
    service_file: &Path,
) -> Vec<OsString> {
    let mut arguments = process::arguments(&[
        "run",
        "--rm",
        "--read-only",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--pids-limit",
        "128",
        "--memory",
        "1g",
        "--network",
        &settings.postgres_client_network,
        "--tmpfs",
        "/tmp:rw,noexec,nosuid,nodev,size=64m,mode=1777",
    ]);
    arguments.extend(process::arguments(&[
        "--user",
        &format!(
            "{}:{}",
            rustix::process::geteuid().as_raw(),
            rustix::process::getegid().as_raw()
        ),
        "--add-host",
        &format!(
            "{}={}",
            settings.postgres_policy.host, settings.postgres_address
        ),
        "--volume",
        &format!(
            "{}:/run/secrets/postgres-service.conf:ro",
            service_file.display()
        ),
        "--volume",
        &format!(
            "{}:{}:ro",
            settings.postgres_policy.ca_file.display(),
            settings.postgres_policy.expected_ca_path.display()
        ),
        "--env",
        "PGSERVICE=scrapper_core",
        "--env",
        "PGSERVICEFILE=/run/secrets/postgres-service.conf",
    ]));
    arguments
}

pub fn tempfile_directory(parent: &Path) -> Result<std::path::PathBuf> {
    let path = parent.join(format!(".operation-{}", uuid::Uuid::new_v4()));
    Directory::open(&path, true, true)?;
    Ok(path)
}

fn validate_credential_files(session: &Path, token: &Path, password: &Path) -> Result<()> {
    let session = read_protected_text(session, 32, 4096)?;
    let token = read_protected_text(token, 32, 4096)?;
    read_protected_text(password, 12, 4096)?;
    if session == token {
        return Err(Error::invalid(
            "Signing and administration files do not satisfy their separation and length policy.",
        ));
    }
    Ok(())
}

pub fn validate_secret_material(settings: &DeploymentSettings) -> Result<()> {
    let paths = |key: &str| {
        settings
            .values
            .get(key)
            .map(std::path::PathBuf::from)
            .ok_or_else(|| Error::invalid("A required signing or administration file is missing."))
    };
    validate_credential_files(
        &paths("SCRAPPER_SESSION_SECRET_FILE")?,
        &paths("SCRAPPER_TOKEN_DERIVATION_SECRET_FILE")?,
        &paths("SCRAPPER_ADMIN_PASSWORD_FILE")?,
    )?;
    for role in [
        DatabaseRole::Runtime,
        DatabaseRole::Schema,
        DatabaseRole::Backup,
    ] {
        settings.database(role)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_uses_runtime_text_bounds_and_compares_normalized_keys_without_echo() {
        let session = b"a".repeat(32);
        let token = b"b".repeat(32);
        let password = b"c".repeat(12);
        let marker = b"PRIVATE_MARKER_DO_NOT_ECHO".repeat(200);
        for (session, token, password, accepted) in [
            (session.clone(), token.clone(), password.clone(), true),
            (session.clone(), b"b".repeat(4096), password.clone(), true),
            (session.clone(), token.clone(), b"c".repeat(4096), true),
            (
                [session.clone(), b"\n".to_vec()].concat(),
                session.clone(),
                password.clone(),
                false,
            ),
            (vec![255; 32], token.clone(), password.clone(), false),
            (
                [session.clone(), b"\tcontrol".to_vec()].concat(),
                token.clone(),
                password.clone(),
                false,
            ),
            (marker.clone(), token.clone(), password.clone(), false),
            (session.clone(), marker.clone(), password.clone(), false),
            (session, token, marker, false),
        ] {
            let temporary = tempfile::tempdir().unwrap();
            let directory = Directory::open(
                &temporary.path().canonicalize().unwrap().join("private"),
                true,
                true,
            )
            .unwrap();
            let session = directory.publish("session", &session).unwrap();
            let token = directory.publish("token", &token).unwrap();
            let password = directory.publish("password", &password).unwrap();
            let result = validate_credential_files(&session, &token, &password);
            assert_eq!(result.is_ok(), accepted);
            if let Err(error) = result {
                let diagnostic = error.to_string();
                assert!(diagnostic.len() < 200);
                assert!(!diagnostic.contains("PRIVATE_MARKER"));
            }
        }
    }
    #[test]
    fn every_live_or_accepted_work_class_blocks_deployment() {
        for counts in [
            ActiveWork {
                client_leases: 1,
                ..ActiveWork::default()
            },
            ActiveWork {
                publication_tasks: 1,
                ..ActiveWork::default()
            },
            ActiveWork {
                verification_tasks: 1,
                ..ActiveWork::default()
            },
            ActiveWork {
                active_uploads: 1,
                ..ActiveWork::default()
            },
            ActiveWork {
                client_leases: -1,
                ..ActiveWork::default()
            },
        ] {
            assert!(counts.ensure_idle().is_err());
        }
        assert!(ActiveWork::default().ensure_idle().is_ok());
    }
    #[test]
    fn compact_inventory_rejects_partial_extra_and_mixed_schemas() {
        let mut tables: Vec<String> = include_str!("../../postgres/sql/compact/tables.sql")
            .split("CREATE TABLE library.")
            .skip(1)
            .map(|s| s.split([' ', '(']).next().unwrap().to_owned())
            .collect();
        tables.sort();
        assert!(validate_compact_work_inventory(&tables, false).is_ok());
        assert!(validate_compact_work_inventory(&tables, true).is_err());
        assert!(validate_compact_work_inventory(&tables[1..], false).is_err());
        let mut extra = tables.clone();
        extra.push("unexpected".into());
        assert!(validate_compact_work_inventory(&extra, false).is_err());
    }
    #[test]
    fn compact_work_counts_are_kind_scoped_and_preserve_recoverable_work() {
        assert!(COMPACT_ACTIVE_WORK.contains("kind='publish'"));
        assert!(COMPACT_ACTIVE_WORK.contains("kind='verify'"));
        assert!(COMPACT_ACTIVE_WORK.contains("upload.kind='upload'"));
        assert!(COMPACT_ACTIVE_WORK.contains("'queued'"));
        assert!(COMPACT_ACTIVE_WORK.contains("'retry_wait'"));
        assert!(COMPACT_ACTIVE_WORK.contains("kind='caption' AND state='leased'"));
    }
}
