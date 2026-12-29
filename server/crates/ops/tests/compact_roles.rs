//! Explicit socket-only compact operator admission, on an owned disposable DB.

use muselens_ops::readiness::probes::verify_compact_role_on;
use muselens_postgres::base::connection::DatabaseRole;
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

    only_old_answers_go(&admin, &runtime, &migration).await;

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

/// Every table but the answers, row by row.
async fn others(admin: &PgPool) -> Vec<(String, String)> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT tablename::text FROM pg_tables WHERE schemaname='library' ORDER BY 1",
    )
    .fetch_all(admin)
    .await
    .unwrap();
    let mut found = Vec::new();
    for table in tables {
        let but = match table.as_str() {
            "receipts" => "kind<>'replay'",
            "events" => "event_type<>'old_answers_deleted'",
            _ => "true",
        };
        let rows: String = sqlx::query_scalar(&format!(
            "SELECT coalesce(string_agg(r::text,chr(10) ORDER BY r::text),'') FROM library.{table} r WHERE {but}"
        ))
        .fetch_one(admin)
        .await
        .unwrap();
        found.push((table, rows));
    }
    found
}
async fn answers(admin: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT response_body->>'name' FROM library.receipts WHERE kind='replay' ORDER BY 1",
    )
    .fetch_all(admin)
    .await
    .unwrap()
}

async fn only_old_answers_go(admin: &PgPool, runtime: &PgPool, migration: &PgPool) {
    use muselens_postgres::base::old_answers::{count, delete};
    for statement in [
        "INSERT INTO library.clients(id,kind,name,os_name,app_version,protocol_version,capabilities,enabled,created_at,last_seen_at)
         VALUES(md5('answers')::uuid,'desktop','Fixture','linux','0','1','{}',true,now(),now())",
        // Each on one side of a border. The clock of a server may have been wrong, too.
        "INSERT INTO library.receipts(kind,agent_id,request_id,request_sha256,response_status,response_body,created_at,expires_at)
         SELECT 'replay',md5('answers')::uuid,gen_random_uuid(),sha256(name::bytea),200,jsonb_build_object('name',name),now()-made,now()-ended
           FROM (VALUES('old 1',interval '31 days',interval '1 day'),('old 2','65 days','35 days'),
                       ('young','29 days','-1 day'),('new','0','-30 days'),
                       ('ended early','3 days','1 day'),('ends late','40 days','-1 day')) v(name,made,ended)",
        // The check of the library goes on from these, however old they are.
        "INSERT INTO library.processing_tasks(kind,state,created_at,finished_at,details)
         SELECT 'archive_scan',state,now()-interval '90 days',now()-interval '90 days','{\"listed\":1}'
           FROM unnest(ARRAY['done','failed']) state",
    ] {
        sqlx::query(statement).execute(admin).await.unwrap();
    }
    let before = others(admin).await;
    assert!(
        before
            .iter()
            .any(|(table, rows)| table == "processing_tasks" && rows.contains("archive_scan"))
    );
    let all = answers(admin).await;
    let found = count(migration, None).await.unwrap();
    assert_eq!((found.old, found.kept), (2, 4));
    assert_eq!(count(migration, Some(found.until)).await.unwrap(), found);

    // Another count, a moment to come and the account of the server delete nothing.
    let later = found.until + chrono::Duration::days(40);
    assert!(delete(migration, found.until, 3).await.is_err());
    assert!(delete(migration, later, 6).await.is_err());
    assert!(delete(runtime, found.until, 2).await.is_err());
    // Nor does one that something points to, with all others.
    sqlx::query("INSERT INTO library.events(event_type,source_key,receipt_id,detail) SELECT 'fixture','answer',id,'{}' FROM library.receipts WHERE response_body->>'name'='old 1'")
        .execute(admin).await.unwrap();
    assert!(delete(migration, found.until, 2).await.is_err());
    sqlx::raw_sql("ALTER TABLE library.events DISABLE TRIGGER protect_events; DELETE FROM library.events WHERE event_type='fixture'; ALTER TABLE library.events ENABLE TRIGGER protect_events")
        .execute(admin).await.unwrap();
    assert_eq!(answers(admin).await, all);
    assert_eq!(others(admin).await, before);

    assert_eq!(delete(migration, found.until, 2).await.unwrap(), found);
    assert_eq!(
        answers(admin).await,
        ["ended early", "ends late", "new", "young"]
    );
    assert_eq!(others(admin).await, before);
    let noted: i64 = sqlx::query_scalar("SELECT (detail->>'deleted')::bigint FROM library.events WHERE event_type='old_answers_deleted'")
        .fetch_one(admin).await.unwrap();
    assert_eq!(noted, 2);
    assert_eq!(count(migration, None).await.unwrap().old, 0);
}
