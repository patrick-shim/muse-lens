//! Explicit, empty-only compact provisioning. Callers own credential lifetime.
use scrapper_core::{Error, Result};
use sqlx::{Executor, PgPool, Postgres, Transaction};

const VACANT: &str = include_str!("../sql/compact/setup/vacant.sql");
const IDENTITY: &str = include_str!("../sql/compact/identity.sql");
const DIGEST: &str = include_str!("../sql/compact/identity.sha256");
const CONNECTION: &str = "SELECT current_database()='instagram_scrapper_db'
 AND current_setting('server_version_num')::int/10000=18
 AND current_setting('server_encoding')='UTF8' AND NOT pg_is_in_recovery()
 AND session_user=current_user
 AND current_user IN ('instagram_runtime','instagram_migration')
 AND EXISTS(SELECT FROM pg_stat_ssl WHERE pid=pg_backend_pid() AND ssl)
 AND NOT EXISTS(SELECT FROM pg_roles WHERE rolname=current_user
 AND (rolsuper OR rolcreaterole OR rolcreatedb OR rolreplication OR rolbypassrls))
 AND NOT EXISTS(SELECT FROM pg_auth_members
 WHERE member=current_user::regrole OR roleid=current_user::regrole)";
const MIGRATION: &str = "SELECT current_user='instagram_migration'
 AND current_setting('default_transaction_read_only')='off'
 AND has_database_privilege(current_database(),'CONNECT')
 AND has_database_privilege(current_database(),'CREATE')
 AND NOT has_database_privilege(current_database(),
 'TEMPORARY,CONNECT WITH GRANT OPTION,CREATE WITH GRANT OPTION')";
const DDL: &[&str] = &[
    include_str!("../sql/compact/tables.sql"),
    include_str!("../sql/compact/photo_library.sql"),
    include_str!("../sql/compact/history.sql"),
    include_str!("../sql/compact/runtime.sql"),
    include_str!("../sql/compact/captions.sql"),
    include_str!("../sql/compact/photos.sql"),
    include_str!("../sql/compact/moves.sql"),
    include_str!("../sql/compact/connections.sql"),
    include_str!("../sql/compact/reservation.sql"),
    include_str!("../sql/compact/grants.sql"),
];

async fn begin(pool: &PgPool, read_only: bool) -> Result<Transaction<'_, Postgres>> {
    let mut tx = pool.begin().await.map_err(super::database_error)?;
    if read_only {
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(super::database_error)?;
    }
    (&mut *tx).execute("SET LOCAL search_path=pg_catalog; SET LOCAL statement_timeout='120s'; SET LOCAL lock_timeout='5s'")
        .await.map_err(super::database_error)?;
    let valid: bool = sqlx::query_scalar(CONNECTION)
        .fetch_one(&mut *tx)
        .await
        .map_err(super::database_error)?;
    if !valid {
        return Err(Error::conflict(
            "Database setup requires the dedicated PostgreSQL identity and TLS.",
        ));
    }
    Ok(tx)
}

/// Report vacancy without changing objects. Occupied does not mean compatible.
pub async fn inspect(pool: &PgPool) -> Result<bool> {
    let mut tx = begin(pool, true).await?;
    let empty = sqlx::query_scalar(VACANT)
        .fetch_one(&mut *tx)
        .await
        .map_err(super::database_error)?;
    tx.rollback().await.map_err(super::database_error)?;
    Ok(empty)
}

// Reuse the exact invoker proof for the fixed runtime principal, without SET ROLE
// or migration-role membership. No submitted text participates in this statement.
fn runtime_privileges() -> String {
    let mut sql = include_str!("../sql/compact/runtime_access.sql")
        .replace("current_user", "'instagram_runtime'");
    for function in [
        "has_database_privilege",
        "has_schema_privilege",
        "has_table_privilege",
        "has_column_privilege",
        "has_sequence_privilege",
        "has_function_privilege",
    ] {
        sql = sql.replace(
            &format!("{function}("),
            &format!("{function}('instagram_runtime',"),
        );
    }
    sql
}

/// Initialize an empty provisioned database, atomically. Never repairs or upgrades.
/// Supply a dedicated one-use migration pool and close it after this operation.
pub async fn initialize(pool: &PgPool) -> Result<()> {
    let mut tx = begin(pool, false).await?;
    let role: bool = sqlx::query_scalar(MIGRATION)
        .fetch_one(&mut *tx)
        .await
        .map_err(super::database_error)?;
    if !role {
        return Err(Error::conflict(
            "Initialization requires the restricted migration role.",
        ));
    }
    let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(crate::schema::OPERATION_LOCK)
        .fetch_one(&mut *tx)
        .await
        .map_err(super::database_error)?;
    if !locked {
        return Err(Error::conflict(
            "Another schema, backup or privilege operation is active.",
        ));
    }
    let empty: bool = sqlx::query_scalar(VACANT)
        .fetch_one(&mut *tx)
        .await
        .map_err(super::database_error)?;
    if !empty {
        return Err(Error::conflict(
            "Initialization refuses a database containing user objects.",
        ));
    }
    for ddl in DDL {
        (&mut *tx)
            .execute(*ddl)
            .await
            .map_err(super::database_error)?;
    }
    (&mut *tx)
        .execute(include_str!("../sql/compact/setup/seed.sql"))
        .await
        .map_err(super::database_error)?;
    sqlx::query("INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at,active)
 VALUES(-3,'deployment','schema',1,jsonb_build_object('sha256',$1::text),'migration',transaction_timestamp(),true)")
        .bind(DIGEST.trim()).execute(&mut *tx).await.map_err(super::database_error)?;
    sqlx::query("INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at,active)
 VALUES(-4,'deployment','product',1,jsonb_build_object('version',$1::text,'build',$2::bigint),'migration',transaction_timestamp(),true)")
        .bind(scrapper_core::PRODUCT_VERSION)
        .bind(scrapper_core::PRODUCT_BUILD)
        .execute(&mut *tx)
        .await
        .map_err(super::database_error)?;
    sqlx::query("SET LOCAL search_path=pg_catalog")
        .execute(&mut *tx)
        .await
        .map_err(super::database_error)?;
    let digest: String = sqlx::query_scalar(IDENTITY)
        .fetch_one(&mut *tx)
        .await
        .map_err(super::database_error)?;
    let runtime: bool = sqlx::query_scalar(&runtime_privileges())
        .fetch_one(&mut *tx)
        .await
        .map_err(super::database_error)?;
    if digest != DIGEST.trim() || !runtime {
        return Err(Error::conflict(
            "Initialized catalog or runtime privileges differ from this build.",
        ));
    }
    tx.commit().await.map_err(super::database_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "Requires tests/compact-library.sh --setup isolated TLS fixture"]
    async fn compact_setup_contract() {
        use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
        let directory = std::path::PathBuf::from(
            std::env::var_os("SCRAPPER_COMPACT_FIXTURE_SOCKET").expect("Owned fixture directory"),
        );
        let ca = std::path::PathBuf::from(
            std::env::var_os("SCRAPPER_COMPACT_SETUP_CA").expect("Owned fixture CA"),
        );
        assert!(directory.is_absolute() && directory.is_dir());
        assert_eq!(ca, directory.join("ca.crt"));
        let port = std::env::var("SCRAPPER_COMPACT_SETUP_PORT")
            .expect("Owned loopback bridge")
            .parse::<u16>()
            .expect("Fixture port");
        assert_ne!(port, 0);
        let options = PgConnectOptions::new()
            .host("127.0.0.1")
            .port(port)
            .database("instagram_scrapper_db")
            .ssl_mode(PgSslMode::VerifyFull)
            .ssl_root_cert(&ca);
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(options.clone().username("postgres"))
            .await
            .expect("Fixture administrator");
        let safe: bool = sqlx::query_scalar(
            "SELECT current_database()='instagram_scrapper_db'
            AND current_user='postgres' AND current_setting('listen_addresses')='127.0.0.1'
            AND current_setting('server_version_num')::int/10000=18
            AND EXISTS(SELECT FROM pg_stat_ssl WHERE pid=pg_backend_pid() AND ssl)
            AND NOT EXISTS(SELECT FROM pg_namespace WHERE nspname='library')",
        )
        .fetch_one(&admin)
        .await
        .unwrap();
        assert!(safe, "Only the fresh isolated TLS fixture is permitted");
        let migration = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(options.clone().username("instagram_migration"))
            .await
            .unwrap();
        let runtime = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(options.username("instagram_runtime"))
            .await
            .unwrap();
        assert!(inspect(&migration).await.unwrap());
        assert!(inspect(&runtime).await.unwrap());
        assert!(
            initialize(&runtime).await.is_err(),
            "Runtime must never initialize"
        );
        assert!(
            initialize(&admin).await.is_err(),
            "Elevated identity must be refused"
        );

        // A table containing synthetic data is preserved by the real refusal path.
        sqlx::raw_sql("CREATE TABLE public.setup_sentinel(id integer PRIMARY KEY); INSERT INTO public.setup_sentinel VALUES(7)")
            .execute(&admin).await.unwrap();
        assert!(!inspect(&migration).await.unwrap());
        assert!(initialize(&migration).await.is_err());
        assert_eq!(
            sqlx::query_scalar::<_, i32>("SELECT id FROM public.setup_sentinel")
                .fetch_one(&admin)
                .await
                .unwrap(),
            7
        );
        sqlx::query("DROP TABLE public.setup_sentinel")
            .execute(&admin)
            .await
            .unwrap();
        sqlx::query(
            "CREATE FUNCTION public.setup_sentinel() RETURNS integer LANGUAGE sql AS 'SELECT 7'",
        )
        .execute(&admin)
        .await
        .unwrap();
        assert!(
            !inspect(&migration).await.unwrap(),
            "A routine-only database is occupied"
        );
        assert!(initialize(&migration).await.is_err());
        sqlx::query("DROP FUNCTION public.setup_sentinel()")
            .execute(&admin)
            .await
            .unwrap();

        // Late runtime privilege failure must roll back every DDL and seed record.
        sqlx::query("GRANT CREATE ON DATABASE instagram_scrapper_db TO instagram_runtime")
            .execute(&admin)
            .await
            .unwrap();
        assert!(initialize(&migration).await.is_err());
        assert!(
            inspect(&migration).await.unwrap(),
            "Late failure must restore emptiness"
        );
        sqlx::query("REVOKE CREATE ON DATABASE instagram_scrapper_db FROM instagram_runtime")
            .execute(&admin)
            .await
            .unwrap();

        let mut held = admin.begin().await.unwrap();
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(crate::schema::OPERATION_LOCK)
            .execute(&mut *held)
            .await
            .unwrap();
        assert!(
            initialize(&migration).await.is_err(),
            "Operation lock must fence initialization"
        );
        assert!(inspect(&migration).await.unwrap());
        held.rollback().await.unwrap();

        let (first, second) = tokio::join!(initialize(&migration), initialize(&migration));
        assert_eq!(
            usize::from(first.is_ok()) + usize::from(second.is_ok()),
            1,
            "Exactly one concurrent initializer may commit"
        );
        assert!(!inspect(&runtime).await.unwrap());
        crate::schema::verify(&runtime)
            .await
            .expect("Exact runtime identity and privileges");
        let mut snapshot = admin.begin().await.unwrap();
        sqlx::query("SET LOCAL search_path=pg_catalog")
            .execute(&mut *snapshot)
            .await
            .unwrap();
        let before: String = sqlx::query_scalar(IDENTITY)
            .fetch_one(&mut *snapshot)
            .await
            .unwrap();
        assert_eq!(before, DIGEST.trim());
        let tables: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname NOT LIKE 'pg_%' AND n.nspname<>'information_schema' AND c.relkind IN ('r','p','f')")
            .fetch_one(&mut *snapshot).await.unwrap();
        assert_eq!(tables, 18);
        let seeds: bool = sqlx::query_scalar("SELECT (SELECT count(*) FROM library.settings)=4
            AND EXISTS(SELECT FROM library.settings WHERE id=-4 AND category='deployment' AND name='product'
              AND active AND document=jsonb_build_object('version',$2::text,'build',$3::bigint))
            AND EXISTS(SELECT FROM library.settings WHERE id=-2 AND NOT EXISTS(SELECT FROM jsonb_each_text(document) WHERE value<>'0'))
            AND EXISTS(SELECT FROM library.settings WHERE id=-3 AND active AND document->>'sha256'=$1)
            AND (SELECT count(*) FROM library.storage_roots)=1
            AND EXISTS(SELECT FROM library.storage_roots WHERE location_key='archive' AND NOT enabled AND archive_uuid IS NULL)")
            .bind(DIGEST.trim())
            .bind(scrapper_core::PRODUCT_VERSION)
            .bind(scrapper_core::PRODUCT_BUILD)
            .fetch_one(&mut *snapshot).await.unwrap();
        assert!(
            seeds,
            "Initialization cannot authorize archive or import fixture history"
        );
        snapshot.rollback().await.unwrap();
        assert!(
            initialize(&migration).await.is_err(),
            "Existing current schema is never reset"
        );
        crate::schema::verify(&runtime).await.unwrap();
        runtime.close().await;
        migration.close().await;
        admin.close().await;
    }

    #[test]
    fn runtime_proof_is_bound_to_fixed_principal() {
        let sql = runtime_privileges();
        assert!(!sql.contains("current_user"));
        assert!(sql.contains("'instagram_runtime'::regrole"));
        for function in [
            "has_database_privilege",
            "has_schema_privilege",
            "has_table_privilege",
            "has_column_privilege",
            "has_sequence_privilege",
            "has_function_privilege",
        ] {
            assert!(sql.contains(&format!("{function}('instagram_runtime',")));
        }
    }

    #[test]
    fn initializer_reuses_only_current_compact_objects() {
        assert_eq!(
            DDL.iter()
                .map(|s| s.matches("CREATE TABLE library.").count())
                .sum::<usize>(),
            18
        );
        for sql in DDL {
            assert!(!sql.contains("CREATE DATABASE"));
            assert!(!sql.contains("CREATE ROLE"));
            assert!(!sql.contains("DROP TABLE"));
        }
        assert!(!DDL.contains(&include_str!("../sql/compact/schema.sql")));
        assert!(VACANT.contains("pg_proc"));
        assert!(VACANT.contains("pg_type"));
    }
}
