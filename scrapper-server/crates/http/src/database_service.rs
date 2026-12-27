//! Privileged, explicit setup. No changes to the running connection pool.
use scrapper_core::{Error, Result, settings::ProfileProcessSettings};
use scrapper_postgres::{
    compact_setup,
    connection::{DatabaseRole, ProtectedDatabaseConfig, connect_pool},
    schema,
};
use std::path::Path;

// Only this directory is writable. Never take a path from a setup request.
const SETTINGS: &str = "/var/lib/scrapper/database";

pub(crate) struct DatabaseInput {
    pub host: String,
    pub port: u16,
    pub runtime_password: String,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DatabaseState {
    Empty,
    Current,
    Incompatible,
    Denied,
}

pub(crate) struct DatabaseCheck {
    pub state: DatabaseState,
}

fn runtime(
    settings: &ProfileProcessSettings,
    input: &DatabaseInput,
) -> Result<ProtectedDatabaseConfig> {
    ProtectedDatabaseConfig::for_setup(
        &settings.database,
        &input.host,
        input.port,
        &input.runtime_password,
        DatabaseRole::Runtime,
    )
}

async fn classify(config: &ProtectedDatabaseConfig) -> Result<DatabaseState> {
    let Ok(pool) = connect_pool(config, 1).await else {
        return Ok(DatabaseState::Denied);
    };
    let state = match compact_setup::inspect(&pool).await {
        Ok(true) => DatabaseState::Empty,
        Ok(false) if schema::verify(&pool).await.is_ok() => DatabaseState::Current,
        Ok(false) => DatabaseState::Incompatible,
        Err(_) => DatabaseState::Denied,
    };
    pool.close().await;
    Ok(state)
}

pub(crate) async fn check(
    settings: &ProfileProcessSettings,
    input: &DatabaseInput,
) -> Result<DatabaseCheck> {
    let config = runtime(settings, input)?;
    Ok(DatabaseCheck {
        state: classify(&config).await?,
    })
}

pub(crate) fn pending(settings: &ProfileProcessSettings) -> Result<Option<(String, u16)>> {
    ProtectedDatabaseConfig::staged_endpoint(Path::new(SETTINGS), &settings.database)
}

pub(crate) async fn save(settings: &ProfileProcessSettings, input: &DatabaseInput) -> Result<()> {
    let config = runtime(settings, input)?;
    if classify(&config).await? != DatabaseState::Current {
        return Err(Error::conflict(
            "Only a verified current database can be staged.",
        ));
    }
    config.stage(Path::new(SETTINGS))
}

pub(crate) async fn initialize(
    settings: &ProfileProcessSettings,
    input: &DatabaseInput,
    migration_password: &str,
) -> Result<DatabaseCheck> {
    // Authentication as runtime must succeed before accepting a second
    // credential. The DDL transaction independently rechecks the target.
    let config = runtime(settings, input)?;
    if classify(&config).await? != DatabaseState::Empty {
        return Err(Error::conflict(
            "The database is not empty or cannot be verified.",
        ));
    }
    let migration = ProtectedDatabaseConfig::for_setup(
        &settings.database,
        &input.host,
        input.port,
        migration_password,
        DatabaseRole::Schema,
    )?;
    let pool = connect_pool(&migration, 1).await?;
    let result = compact_setup::initialize(&pool).await;
    pool.close().await;
    result?;
    let state = classify(&config).await?;
    if state != DatabaseState::Current {
        return Err(Error::conflict(
            "Initialization finished but runtime verification is unavailable.",
        ));
    }
    Ok(DatabaseCheck { state })
}
