//! Explicit socket-only compact operator admission, on an owned disposable DB.

use muselens_ops::probes::verify_compact_role_on;
use muselens_postgres::connection::DatabaseRole;
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::path::Path;

async fn connect(socket: &Path, user: &str) -> PgPool {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            PgConnectOptions::new()
                .socket(socket)
                .port(5432)
                .username(user)
                .database("muselens_db")
                .ssl_mode(PgSslMode::Disable),
        )
        .await
        .expect("Connect explicit operator fixture socket");
    let boundary: (String, String, i32) = sqlx::query_as(
        "SELECT current_database(),current_setting('listen_addresses'),current_setting('server_version_num')::int/10000"
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(boundary, ("muselens_db".into(), String::new(), 18));
    pool
}

#[tokio::test]
#[ignore = "Requires explicit disconnected compact operator fixture socket"]
async fn exact_compact_operator_roles_and_deployment_guards() {
    let socket = std::path::PathBuf::from(
        std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET")
            .expect("Explicit disposable fixture socket is required"),
    );
    assert!(socket.is_absolute() && socket.is_dir());
    let admin = connect(&socket, "postgres").await;
    let runtime = connect(&socket, "muselens_runtime").await;
    let migration = connect(&socket, "muselens_migration").await;
    let backup = connect(&socket, "muselens_backup").await;
    for (pool, role) in [
        (&runtime, DatabaseRole::Runtime),
        (&migration, DatabaseRole::Schema),
        (&backup, DatabaseRole::Backup),
    ] {
        verify_compact_role_on(pool, role)
            .await
            .expect("Exact compact operator role admission");
    }
    assert!(
        verify_compact_role_on(&backup, DatabaseRole::Runtime)
            .await
            .is_err()
    );
    assert!(
        verify_compact_role_on(&runtime, DatabaseRole::Schema)
            .await
            .is_err()
    );

    // Restore each changed fixture input before asserting the negative result.
    sqlx::query("GRANT DELETE ON library.events TO muselens_runtime")
        .execute(&admin)
        .await
        .unwrap();
    let rejected = verify_compact_role_on(&runtime, DatabaseRole::Runtime)
        .await
        .is_err();
    sqlx::query("REVOKE DELETE ON library.events FROM muselens_runtime")
        .execute(&admin)
        .await
        .unwrap();
    assert!(rejected, "Runtime write escalation must be refused");

    sqlx::query("ALTER TABLE library.events OWNER TO postgres")
        .execute(&admin)
        .await
        .unwrap();
    let rejected = verify_compact_role_on(&migration, DatabaseRole::Schema)
        .await
        .is_err();
    sqlx::query("ALTER TABLE library.events OWNER TO muselens_migration")
        .execute(&admin)
        .await
        .unwrap();
    assert!(rejected, "Migration role must own the complete schema");

    sqlx::query(
        "UPDATE library.settings SET document=jsonb_build_object('sha256','invalid') WHERE id=-3",
    )
    .execute(&admin)
    .await
    .unwrap();
    let rejected = verify_compact_role_on(&backup, DatabaseRole::Backup)
        .await
        .is_err();
    sqlx::query(
        "UPDATE library.settings SET document=jsonb_build_object('sha256',$1::text) WHERE id=-3",
    )
    .bind(include_str!("../../postgres/sql/compact/identity.sha256").trim())
    .execute(&admin)
    .await
    .unwrap();
    assert!(rejected, "Deployment identity mismatch must be refused");

    sqlx::query("ALTER TABLE library.events DISABLE TRIGGER protect_events")
        .execute(&admin)
        .await
        .unwrap();
    let rejected = verify_compact_role_on(&backup, DatabaseRole::Backup)
        .await
        .is_err();
    sqlx::query("ALTER TABLE library.events ENABLE TRIGGER protect_events")
        .execute(&admin)
        .await
        .unwrap();
    assert!(
        rejected,
        "Disabled immutable guard must invalidate catalog identity"
    );

    sqlx::query(
        "CREATE FUNCTION public.compact_operator_fixture() RETURNS integer LANGUAGE sql RETURN 1",
    )
    .execute(&admin)
    .await
    .unwrap();
    let rejected = verify_compact_role_on(&migration, DatabaseRole::Schema)
        .await
        .is_err();
    sqlx::query("DROP FUNCTION public.compact_operator_fixture()")
        .execute(&admin)
        .await
        .unwrap();
    assert!(rejected, "Mixed user routines must be refused");

    sqlx::query("GRANT INSERT ON library.events TO muselens_backup")
        .execute(&admin)
        .await
        .unwrap();
    let rejected = verify_compact_role_on(&backup, DatabaseRole::Backup)
        .await
        .is_err();
    sqlx::query("REVOKE INSERT ON library.events FROM muselens_backup")
        .execute(&admin)
        .await
        .unwrap();
    assert!(rejected, "Backup role must remain read-only");

    sqlx::query("INSERT INTO library.storage_roots(location_key,location_kind,display_name,created_at,scanner_source_id,scanner_relative_prefix) VALUES('operator_fixture','local_archive','Fixture','fixture','00000000-0000-0000-0000-000000000001','fixture')")
        .execute(&admin).await.unwrap();
    let rejected = verify_compact_role_on(&runtime, DatabaseRole::Runtime)
        .await
        .is_err();
    sqlx::query("DELETE FROM library.storage_roots WHERE location_key='operator_fixture'")
        .execute(&admin)
        .await
        .unwrap();
    assert!(rejected, "External Scanner binding must be refused");

    for (pool, role) in [
        (&runtime, DatabaseRole::Runtime),
        (&migration, DatabaseRole::Schema),
        (&backup, DatabaseRole::Backup),
    ] {
        verify_compact_role_on(pool, role)
            .await
            .expect("Fixture role state restored");
    }
    runtime.close().await;
    migration.close().await;
    backup.close().await;
    admin.close().await;
}
