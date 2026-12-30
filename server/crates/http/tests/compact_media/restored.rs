//! The database is lost and comes back from a backup, while photos were stored, renamed and
//! deleted after it. Then the archive decides: nothing in it changes, the records follow it,
//! nothing is stored twice, and the server from before stores nothing any more.
use super::*;
use crate::cuts::files;
use muselens_core::{
    archive::library_check::ArchiveCheckDesk, contracts::archive_check::CheckKind,
};
use muselens_media::{
    library::{chores::Chore, library_runs::LibraryRuns},
    storage::ARCHIVE_OWNER,
};
use muselens_postgres::{
    archive::library_checks::LibraryChecks, base::life, photos::worker::registry::Away,
};
use sqlx::{
    Connection, PgConnection,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::{collections::BTreeMap, sync::Arc};

const IN_USE: &str = "muselens_db";
const BACKUP: &str = "backup_dev";
/// The database of the server from before, which its owner believes to be lost.
const BEFORE: &str = "before_dev";

fn options(account: &str, database: &str) -> PgConnectOptions {
    PgConnectOptions::new()
        .socket(std::env::var_os("MUSELENS_COMPACT_FIXTURE_SOCKET").unwrap())
        .port(5432)
        .username(account)
        .database(database)
        .ssl_mode(PgSslMode::Disable)
}
async fn administrate(statements: &[String]) {
    let mut administrator = PgConnection::connect_with(&options("postgres", "postgres"))
        .await
        .unwrap();
    // The connections of the server come back by themselves.
    let alone = format!(
        "SELECT pg_terminate_backend(pid,5000) FROM pg_stat_activity WHERE datname IN ('{IN_USE}','{BACKUP}','{BEFORE}')"
    );
    for statement in statements {
        sqlx::query(&alone)
            .execute(&mut administrator)
            .await
            .unwrap();
        sqlx::query(statement)
            .execute(&mut administrator)
            .await
            .unwrap();
    }
}
async fn back_up() {
    administrate(&[
        format!("DROP DATABASE IF EXISTS {BACKUP}"),
        format!("CREATE DATABASE {BACKUP} TEMPLATE {IN_USE}"),
        format!("REVOKE CREATE,TEMPORARY ON DATABASE {BACKUP} FROM PUBLIC"),
    ])
    .await;
}
/// As `muselens-ops restore` does it. Says how many computers have to come again.
async fn restore(keep_computers: bool) -> i64 {
    administrate(&[
        format!("DROP DATABASE IF EXISTS {BEFORE}"),
        format!("ALTER DATABASE {IN_USE} RENAME TO {BEFORE}"),
        format!("ALTER DATABASE {BACKUP} RENAME TO {IN_USE}"),
    ])
    .await;
    let mut owner = PgConnection::connect_with(&options("postgres", IN_USE))
        .await
        .unwrap();
    life::begin_anew(&mut owner, keep_computers, "restore")
        .await
        .unwrap()
}

impl Nas {
    fn on_disk(&self) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        files(&self.h.archive_root, &self.h.archive_root, &mut found);
        found.remove(ARCHIVE_OWNER);
        found
    }
    async fn booked(&self) -> BTreeMap<String, String> {
        let booked: Vec<(String, String)> = sqlx::query_as(
            "SELECT l.relative_path,p.sha256 FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id WHERE l.state IN ('retained','conflicting') AND l.absent_at IS NULL",
        )
        .fetch_all(&self.h.pool)
        .await
        .unwrap();
        booked.into_iter().collect()
    }
    fn named(&self) -> Uuid {
        let text = std::fs::read_to_string(self.h.archive_root.join(ARCHIVE_OWNER)).unwrap();
        text.parse().unwrap()
    }
    async fn life(&self) -> life::Life {
        let mut connection = self.h.pool.acquire().await.unwrap();
        life::life(&mut connection, "fixture").await.unwrap()
    }
    async fn server_starts(&mut self) {
        self.worker = self.h.worker().with_moves(self.h.archive());
        self.worker.start().await.unwrap();
        self.worker_id = sqlx::query_scalar(
            "SELECT id FROM library.clients WHERE kind='worker' ORDER BY last_seen_at DESC LIMIT 1",
        )
        .fetch_one(&self.h.pool)
        .await
        .unwrap();
        self.h.drain(&mut self.worker).await;
    }
    async fn state_of_archive(&self) -> Option<String> {
        sqlx::query_scalar("SELECT last_error FROM library.storage_roots WHERE location_key=$1")
            .bind("compact_fixture")
            .fetch_one(&self.h.pool)
            .await
            .unwrap()
    }
    /// The check of the whole archive, which the server also does each night.
    async fn compare(&self) {
        let desk = LibraryChecks::new(self.h.pool.clone());
        let runs = LibraryRuns::new(self.h.pool.clone(), self.h.archive())
            .with(|check| check.settled_for(Duration::ZERO));
        // What the backup knows and nobody sees is looked for once more before it counts.
        for _ in 0..2 {
            desk.run(CheckKind::Full, "owner").await.unwrap();
            assert!(runs.run(self.worker_id).await.unwrap());
        }
        let last = desk.status().await.unwrap().last.unwrap();
        assert_eq!(last.failed, None);
        assert!(last.report.unwrap().agrees != Some(false));
    }
    /// The computer that held the job of the backup never comes back to it.
    async fn the_lease_ends(&self) {
        sqlx::query("UPDATE library.job_runs SET lease_expires_at=clock_timestamp() WHERE state IN ('leased','running')")
            .execute(&self.h.pool)
            .await
            .unwrap();
    }
    async fn is_let_in(&self) -> bool {
        let path = format!("/api/v1/agents/{}/profiles", self.client.id);
        let token = Some(self.client.token.as_str());
        let reply = self.h.api("GET", &path, token, None, None).await;
        reply.status == StatusCode::OK
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn a_restored_database_follows_the_archive() {
    let mut nas = Nas::new().await;
    let first = nas.life().await;
    assert_eq!((nas.named(), first.claims), (first.id, false));
    let photos: Vec<Vec<u8>> = (0..7).map(|number| png([7, 7, number, 255])).collect();
    let posts: Vec<(&str, &[u8])> = [
        "BACK0", "BACK1", "BACK2", "BACK3", "BACK4", "BACK5", "BACK6",
    ]
    .into_iter()
    .zip(photos.iter().map(Vec::as_slice))
    .collect();
    nas.collect(&posts[..4]).await;

    // A computer is at work while the backup is made. It ends that work afterwards.
    let open = nas.begin().await;
    nas.h.discover(&nas.client, &open.claim, &["BACK4"]).await;
    back_up().await;
    nas.server_starts().await;
    nas.download(&open, "BACK4", posts[4].1, Human).await;
    nas.end(&open).await;
    nas.collect(&posts[..6]).await;
    let folder = nas.h.archive_root.join("Photos");
    let at = |path: String| nas.h.archive_root.join(path);
    std::fs::rename(
        at(nas.path_of("BACK0").await),
        folder.join("내가 바꾼 이름.png"),
    )
    .unwrap();
    std::fs::remove_file(at(nas.path_of("BACK1").await)).unwrap();
    std::fs::write(folder.join("내가 넣은 사진.png"), png([9, 9, 9, 255])).unwrap();
    let archive = nas.on_disk();
    assert_eq!(archive.len(), 6);

    assert_eq!(restore(false).await, 1);
    let second = nas.life().await;
    assert!(second.id != first.id && second.claims);
    assert!(!nas.is_let_in().await, "a computer has to be let in again");
    nas.server_starts().await;
    assert_eq!(nas.named(), second.id);
    assert!(!nas.life().await.claims);
    assert_eq!(nas.on_disk(), archive, "nothing changed on the archive");

    // The computer of the server from before is switched on again.
    let before = PgPoolOptions::new()
        .connect_with(options("muselens_runtime", BEFORE))
        .await
        .unwrap();
    let mut old = nas
        .h
        .worker_of(before.clone(), Arc::new(nas.h.archive()))
        .with_moves(nas.h.archive());
    assert!(old.start().await.is_err(), "two servers store photos");
    assert_eq!(nas.named(), second.id);
    let told: Option<String> =
        sqlx::query_scalar("SELECT last_error FROM library.storage_roots WHERE enabled")
            .fetch_one(&before)
            .await
            .unwrap();
    assert_eq!(told.as_deref(), Some(Away::OfAnother.as_str()));
    assert_eq!(nas.state_of_archive().await, None);

    nas.compare().await;
    assert_eq!(nas.on_disk(), archive);
    assert_eq!(
        nas.booked().await,
        archive,
        "the records follow the archive"
    );
    nas.h.keeps_its_promises("after a restore").await;

    // The same posts once more: only the deleted photo and the new one are missing.
    let capabilities = nas.client.capabilities.clone();
    nas.client = nas.h.enroll("HTTP download fixture").await;
    nas.client.capabilities = capabilities;
    nas.the_lease_ends().await;
    nas.collect(&posts).await;
    let after = nas.on_disk();
    assert_eq!(after.len(), archive.len() + 2, "{after:#?}");
    assert!(
        archive
            .iter()
            .all(|(path, sum)| after.get(path) == Some(sum))
    );
    let mut contents: Vec<&String> = after.values().collect();
    contents.sort_unstable();
    contents.dedup();
    assert_eq!(contents.len(), after.len(), "a photo was stored twice");
    assert_eq!(nas.booked().await, after);
    nas.h.keeps_its_promises("after collecting again").await;

    // The owner wants the one from before after all.
    let mut connection = before.acquire().await.unwrap();
    life::claims(&mut connection, true, "operator")
        .await
        .unwrap();
    drop(connection);
    old.start().await.unwrap();
    assert_eq!(nas.named(), first.id);
    assert!(nas.h.worker().start().await.is_err());
    assert_eq!(
        nas.state_of_archive().await.as_deref(),
        Some(Away::OfAnother.as_str())
    );
    drop(old);
    before.close().await;
}
