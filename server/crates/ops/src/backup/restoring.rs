//! Makes the database again from a set, on a PostgreSQL that lost it or never had it.
use super::*;
use muselens_postgres::base::{
    life,
    provisioning::{self, Administrator, Ground},
};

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
    /// So many computers have to be let in again.
    pub computers_to_connect: i64,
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
    keep_computers: bool,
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
    // Before the accounts have their rights, so that no server can use one that is not done.
    let computers = async {
        let mut connection = owner
            .acquire()
            .await
            .map_err(|_| Error::unavailable("The restored database does not answer."))?;
        life::begin_anew(&mut connection, keep_computers, "restore").await
    }
    .await?;
    provisioning::open(&owner).await?;
    owner.close().await;
    for role in DatabaseRole::ALL {
        let pool = probes::pool(settings, role).await?;
        probes::verify_compact_role_on(&pool, role).await?;
        pool.close().await;
    }
    count(settings, set.manifest.created_at, computers).await
}

async fn load(
    settings: &DeploymentSettings,
    directory: &Directory,
    set: &VerifiedBackup,
) -> Result<()> {
    let temporary = probes::tempfile_directory(directory.path())?;
    let service = temporary.join("restore.conf");
    let result = async {
        settings
            .database(DatabaseRole::Schema)?
            .write_service_file(&service, "muselens_core")?;
        let mut arguments = probes::postgres_client_arguments(settings, &service);
        arguments.extend([
            OsString::from("--interactive"),
            OsString::from(&settings.postgres_client_image),
        ]);
        pg_restore(
            settings,
            arguments,
            "service=muselens_core",
            set,
            Duration::from_secs(3600),
        )
        .await
    }
    .await;
    let _ = std::fs::remove_file(service);
    let _ = std::fs::remove_dir(temporary);
    result
}

/// Everything of a set, or nothing. `arguments` lead to the container that has the program.
pub(super) async fn pg_restore(
    settings: &DeploymentSettings,
    mut arguments: Vec<OsString>,
    connection: &str,
    set: &VerifiedBackup,
    limit: Duration,
) -> Result<()> {
    arguments.extend(process::arguments(&[
        "pg_restore",
        &format!("--dbname={connection}"),
        "--single-transaction",
        "--no-owner",
        "--no-acl",
    ]));
    let dump = sealing::open(settings, open_private(&set.path, MAX_BACKUP_BYTES)?)?;
    process::docker_in(&arguments, limit, dump).await
}

/// Profiles, posts and photos.
pub(super) async fn counts(pool: &sqlx::PgPool) -> Result<(i64, i64, i64)> {
    sqlx::query_as(
        "SELECT (SELECT count(*) FROM library.profiles),(SELECT count(*) FROM library.posts),
 (SELECT count(*) FROM library.photos)",
    )
    .fetch_one(pool)
    .await
    .map_err(|_| Error::unavailable("The restored records could not be counted."))
}

async fn count(
    settings: &DeploymentSettings,
    made_at: DateTime<Utc>,
    computers_to_connect: i64,
) -> Result<Restored> {
    let pool = probes::pool(settings, DatabaseRole::Runtime).await?;
    let (profiles, posts, photos) = counts(&pool).await?;
    pool.close().await;
    Ok(Restored {
        database: settings.postgres_policy.database.clone(),
        made_at,
        computers_to_connect,
        profiles,
        posts,
        photos,
    })
}
