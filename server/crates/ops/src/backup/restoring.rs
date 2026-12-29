//! Makes the database again from a set, on a PostgreSQL that lost it or never had it.
use super::*;
use muselens_postgres::base::provisioning::{self, Administrator, Ground};

/// What a person agrees to before anything is made.
#[derive(Serialize)]
pub struct Plan {
    pub database: String,
    pub server: String,
    pub made_at: DateTime<Utc>,
    pub accounts_to_make: Vec<&'static str>,
    pub database_to_make: bool,
}

#[derive(Serialize)]
pub struct Restored {
    pub database: String,
    pub made_at: DateTime<Utc>,
    pub profiles: i64,
    pub posts: i64,
    pub photos: i64,
}

/// Reads the set and looks at the ground. Changes nothing.
pub async fn plan(
    settings: &DeploymentSettings,
    path: &Path,
    administrator: &Administrator,
) -> Result<Plan> {
    let set = whole_set(settings, path).await?;
    let Ground { accounts, database } = administrator.look().await?;
    Ok(Plan {
        database: settings.postgres_policy.database.clone(),
        server: settings.postgres_policy.host.clone(),
        made_at: set.manifest.created_at,
        accounts_to_make: DatabaseRole::ALL
            .map(DatabaseRole::name)
            .into_iter()
            .filter(|name| !accounts.contains(name))
            .collect(),
        database_to_make: !database,
    })
}

/// The tables come in one transaction, so a run that is cut leaves an empty database and the
/// same command does it again.
pub async fn restore(
    settings: &DeploymentSettings,
    path: &Path,
    administrator: &Administrator,
) -> Result<Restored> {
    let directory = Directory::open(&settings.backup_directory, false, true)?;
    directory.lock_exclusive()?;
    let set = whole_set(settings, path).await?;
    let mut accounts = Vec::new();
    for role in DatabaseRole::ALL {
        accounts.push(settings.database(role)?);
    }
    administrator.prepare(&accounts).await?;
    // An account that was there keeps its password. It has to be the one of the settings.
    for role in DatabaseRole::ALL {
        probes::pool(settings, role).await?.close().await;
    }
    load(settings, &directory, &set).await?;
    let owner = probes::pool(settings, DatabaseRole::Schema).await?;
    provisioning::open(&owner).await?;
    owner.close().await;
    for role in DatabaseRole::ALL {
        let pool = probes::pool(settings, role).await?;
        probes::verify_compact_role_on(&pool, role).await?;
        pool.close().await;
    }
    count(settings, set.manifest.created_at).await
}

async fn load(
    settings: &DeploymentSettings,
    directory: &Directory,
    set: &VerifiedBackup,
) -> Result<()> {
    let name = &set.manifest.backup_file;
    let temporary = probes::tempfile_directory(directory.path())?;
    let service = temporary.join("restore.conf");
    let result = async {
        settings
            .database(DatabaseRole::Schema)?
            .write_service_file(&service, "muselens_core")?;
        let mut arguments = probes::postgres_client_arguments(settings, &service);
        arguments.extend([
            OsString::from("--volume"),
            OsString::from(format!("{}:/backup:ro", directory.path().display())),
            OsString::from(&settings.postgres_client_image),
        ]);
        arguments.extend(process::arguments(&[
            "pg_restore",
            "--dbname=service=muselens_core",
            "--single-transaction",
            "--no-owner",
            "--no-acl",
            &format!("/backup/{name}"),
        ]));
        process::docker(&arguments, Duration::from_secs(3600)).await
    }
    .await;
    let _ = std::fs::remove_file(service);
    let _ = std::fs::remove_dir(temporary);
    result.map(|_| ())
}

async fn count(settings: &DeploymentSettings, made_at: DateTime<Utc>) -> Result<Restored> {
    let pool = probes::pool(settings, DatabaseRole::Runtime).await?;
    let (profiles, posts, photos) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM library.profiles),(SELECT count(*) FROM library.posts),
 (SELECT count(*) FROM library.photos)",
    )
    .fetch_one(&pool)
    .await
    .map_err(|_| Error::unavailable("The restored records could not be counted."))?;
    pool.close().await;
    Ok(Restored {
        database: settings.postgres_policy.database.clone(),
        made_at,
        profiles,
        posts,
        photos,
    })
}
