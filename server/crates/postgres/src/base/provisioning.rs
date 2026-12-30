//! The ground that a new database is made on and a lost one restored: its accounts and an empty
//! database with the rights of each. Only what is missing is made. Nothing that is there is ever changed or removed.
use crate::base::connection::{DatabasePolicy, DatabaseRole, ProtectedDatabaseConfig, SESSION};
use muselens_core::{Error, Result};
use sqlx::{
    ConnectOptions, Executor, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::{path::Path, time::Duration};

const VACANT: &str = include_str!("../../sql/compact/setup/vacant.sql");
const GRANTS: &str = include_str!("../../sql/compact/grants.sql");
/// The tables of MuseLens alone. A plain ANALYZE also tries those of PostgreSQL itself, and warns
/// of each one that the owner of ours may not read.
const ANALYZE: &str = "SELECT 'ANALYZE '||string_agg(oid::regclass::text,',' ORDER BY oid)
 FROM pg_class WHERE relnamespace='library'::regnamespace AND relkind IN ('r','p','m')";
/// Every PostgreSQL has it, also one that nobody used yet.
const FIRST_DATABASE: &str = "postgres";

/// The account of the person who looks after PostgreSQL. Its password is never shown or kept.
pub struct Administrator {
    options: PgConnectOptions,
    database: String,
}

/// What is there already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ground {
    pub accounts: Vec<&'static str>,
    pub database: bool,
}

impl Administrator {
    pub fn new(policy: &DatabasePolicy, name: &str, password: &str) -> Self {
        let options = PgConnectOptions::new()
            .host(&policy.host)
            .port(policy.port)
            .username(name)
            .password(password)
            .ssl_mode(PgSslMode::VerifyFull)
            .ssl_root_cert(&policy.ca_file)
            .application_name("muselens-administrator")
            .options(SESSION)
            .disable_statement_logging();
        Self {
            options,
            database: policy.database.clone(),
        }
    }

    /// The superuser of a PostgreSQL that only this computer reaches, through a socket in a
    /// folder of its own, and that lets every account in. Nothing but a trial is made there.
    pub fn beside(socket: &Path, database: &str) -> Self {
        let options = PgConnectOptions::new_without_pgpass()
            .socket(socket)
            .port(5432)
            .username("postgres")
            .ssl_mode(PgSslMode::Disable)
            .application_name("muselens-trial")
            .options(SESSION)
            // Making it anew says much that nobody has to read.
            .options([("client_min_messages", "warning")])
            .disable_statement_logging();
        Self {
            options,
            database: database.to_owned(),
        }
    }
    pub fn database(&self) -> &str {
        &self.database
    }
    /// Another account of [`Self::beside`] in the database.
    pub async fn as_account(&self, role: DatabaseRole) -> Result<PgPool> {
        connect(self.options.clone().username(role.name()), &self.database).await
    }

    async fn pool(&self, database: &str) -> Result<PgPool> {
        connect(self.options.clone(), database).await
    }
}
async fn connect(options: PgConnectOptions, database: &str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(options.database(database))
        .await
        .map_err(crate::database_error)
}

impl Administrator {
    pub async fn answers(&self) -> bool {
        self.pool(FIRST_DATABASE).await.is_ok()
    }

    /// Reads only. A database with anything in it is refused, whatever that is.
    pub async fn look(&self) -> Result<Ground> {
        let pool = self.pool(FIRST_DATABASE).await?;
        // PostgreSQL makes an account that is not a superuser a member of every account it
        // creates, and MuseLens accepts no account with members.
        let fit: bool = sqlx::query_scalar(
            "SELECT current_setting('server_version_num')::int/10000=18 AND NOT pg_is_in_recovery()
 AND (SELECT rolsuper FROM pg_roles WHERE rolname=current_user)",
        )
        .fetch_one(&pool)
        .await
        .map_err(crate::database_error)?;
        if !fit {
            return Err(Error::conflict(
                "This needs PostgreSQL 18 that takes changes and an account that is its superuser.",
            ));
        }
        let mut accounts = Vec::new();
        for role in DatabaseRole::ALL {
            if self.has_account(&pool, role).await? {
                accounts.push(role.name());
            }
        }
        let database: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_database WHERE datname=$1)")
                .bind(&self.database)
                .fetch_one(&pool)
                .await
                .map_err(crate::database_error)?;
        pool.close().await;
        if database {
            let inside = self.pool(&self.database).await?;
            let usable: bool = sqlx::query_scalar(VACANT)
                .fetch_one(&inside)
                .await
                .map_err(crate::database_error)?;
            let encoded: bool =
                sqlx::query_scalar("SELECT current_setting('server_encoding')='UTF8'")
                    .fetch_one(&inside)
                    .await
                    .map_err(crate::database_error)?;
            inside.close().await;
            if !usable || !encoded {
                return Err(Error::conflict(
                    "The database is not empty or not UTF8. Only an empty one is taken, so nothing was changed.",
                ));
            }
        }
        Ok(Ground { accounts, database })
    }

    async fn has_account(&self, pool: &PgPool, role: DatabaseRole) -> Result<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_roles WHERE rolname=$1)")
            .bind(role.name())
            .fetch_one(pool)
            .await
            .map_err(crate::database_error)
    }

    /// Makes the missing accounts with the passwords the server will use, then the database.
    pub async fn prepare(&self, accounts: &[ProtectedDatabaseConfig]) -> Result<()> {
        let pool = self.pool(FIRST_DATABASE).await?;
        // A statement with a password must not end in the log of PostgreSQL.
        pool.execute(
            "SET log_statement='none'; SET log_min_duration_statement=-1;
 SET log_min_error_statement='panic'; SET password_encryption='scram-sha-256'",
        )
        .await
        .map_err(crate::database_error)?;
        for account in accounts {
            if !self.has_account(&pool, account.role()).await? {
                self.say(
                    &pool,
                    "SELECT format('CREATE ROLE %I LOGIN PASSWORD %L',$1::text,$2::text)",
                    [account.role().name(), account.password()],
                )
                .await?;
            }
        }
        self.make(&pool).await?;
        pool.close().await;
        Ok(())
    }
    /// The same for a PostgreSQL that is only [`Self::beside`], whose accounts need no password.
    pub async fn prepare_trial(&self) -> Result<()> {
        let pool = self.pool(FIRST_DATABASE).await?;
        for role in DatabaseRole::ALL {
            let make = "SELECT format('CREATE ROLE %I LOGIN %s',$1::text,$2::text)";
            self.say(&pool, make, [role.name(), ""]).await?;
        }
        self.make(&pool).await?;
        pool.close().await;
        Ok(())
    }
    /// The database and who may enter it.
    async fn make(&self, pool: &PgPool) -> Result<()> {
        let database = self.database.as_str();
        if !self.look().await?.database {
            self.say(
                pool,
                "SELECT format('CREATE DATABASE %I TEMPLATE template0 ENCODING %L',$1::text,$2::text)",
                [database, "UTF8"],
            )
            .await?;
        }
        self.say(
            pool,
            "SELECT format('REVOKE CREATE,TEMPORARY ON DATABASE %I FROM %s',$1::text,$2::text)",
            [database, "PUBLIC"],
        )
        .await?;
        for role in DatabaseRole::ALL {
            let rights = match role {
                DatabaseRole::Schema => {
                    "SELECT format('GRANT CONNECT,CREATE ON DATABASE %I TO %I',$1::text,$2::text)"
                }
                _ => "SELECT format('GRANT CONNECT ON DATABASE %I TO %I',$1::text,$2::text)",
            };
            self.say(pool, rights, [database, role.name()]).await?;
        }
        Ok(())
    }

    /// PostgreSQL itself quotes the names and the password. Then the statement is said.
    async fn say(&self, pool: &PgPool, form: &str, values: [&str; 2]) -> Result<()> {
        let statement: String = sqlx::query_scalar(form)
            .bind(values[0])
            .bind(values[1])
            .fetch_one(pool)
            .await
            .map_err(crate::database_error)?;
        pool.execute(statement.as_str())
            .await
            .map_err(crate::database_error)?;
        Ok(())
    }
}

/// The last step, as the owner of the restored tables: what each account may do with them, and
/// the numbers PostgreSQL plans its queries with.
pub async fn open(owner: &PgPool) -> Result<()> {
    let mut transaction = owner.begin().await.map_err(crate::database_error)?;
    transaction
        .execute(GRANTS)
        .await
        .map_err(crate::database_error)?;
    transaction.commit().await.map_err(crate::database_error)?;
    let statement: String = sqlx::query_scalar(ANALYZE)
        .fetch_one(owner)
        .await
        .map_err(crate::database_error)?;
    owner
        .execute(statement.as_str())
        .await
        .map_err(crate::database_error)?;
    Ok(())
}
