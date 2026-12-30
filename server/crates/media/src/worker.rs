//! Process composition, fair queues and independent lease heartbeats.
mod binding;
mod events;
mod moves;
mod running;
mod tasks;
use crate::{
    base::resilience::{
        BindingCheckSchedule, LeaseRecoverySchedule, fenced_transition, lease_guarded, lease_lost,
        transient_worker_failure,
    },
    library::watch::ArchiveWatch,
    pictures::decoder::NativeImageInspector,
    publishing::workflow::{ArchiveVerifier, PublicationService},
    storage::{FilesystemArchive, staged_ready_keys, verify_staging_root},
};
use crate::{
    library::{checks::Checks, chores::AnyChore, library_runs::LibraryRuns},
    mover::{DatabaseJournal, Mover, Outcome},
};
use muselens_core::base::limits::writer_retry;
use muselens_core::services::web_views::MaintenanceDesk;
use muselens_core::{
    Error, Result,
    base::retry::Backoff,
    photos::media::{
        ArchiveStorage, ArchiveVerificationClaim, ImageInspector, PublicationClaim, ReceiptState,
    },
    setup::settings::WorkerProcessSettings,
};
use muselens_postgres::archive::moves::ArchiveMoves;
use muselens_postgres::base::bell::Bell;
use muselens_postgres::base::maintenance::MaintenanceRepository;
use muselens_postgres::collection::chosen::ChosenRepository;
use muselens_postgres::{
    base::{
        connection::{DatabasePolicy, DatabaseRole, ProtectedDatabaseConfig, connect_pool},
        life::Standing,
        schema,
    },
    photos::worker::{
        Blame,
        jobs::JobFinalizer,
        publication::PublicationStore,
        queue::PublicationQueue,
        receipts::ReceiptVerificationStore,
        registry::{Away, Presence, WorkerRegistry},
        scanner::ScannerCatalog,
    },
};
use sqlx::PgPool;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    ops::AsyncFnMut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::watch;
use uuid::Uuid;

pub(crate) use binding::admit;
use events::*;
pub use events::{command_arguments, invalid_command_event, runtime_failure_event};
use moves::*;
pub use running::run;
use tasks::Failed;

pub struct ArchiveWorker {
    moves: Option<Moves>,
    checks: Option<Checks>,
    /// The work on the whole archive, each beside the others.
    chores: Vec<Box<dyn AnyChore>>,
    settings: WorkerProcessSettings,
    pool: PgPool,
    registry: WorkerRegistry,
    scanner: Arc<ScannerCatalog>,
    queue: Arc<PublicationQueue>,
    receipts: Arc<ReceiptVerificationStore>,
    jobs: JobFinalizer,
    storage: Arc<dyn ArchiveStorage>,
    inspector: Arc<dyn ImageInspector>,
    publications: PublicationService,
    verifier: ArchiveVerifier,
    worker_id: Option<Uuid>,
    presence: Option<Presence>,
    prefer_verification: bool,
    /// The database was too busy to hear that this task failed.
    failed: Option<Failed>,
    /// The archive had room for photos at the last look.
    room: bool,
    /// A photo could not be stored although the archive looks well. It counts as away until a
    /// small file can be written: a NAS may refuse what the rights of its folders promise.
    in_doubt: AtomicBool,
    tidy_at: Instant,
    binding_checks: BindingCheckSchedule,
    lease_recovery: LeaseRecoverySchedule,
}
impl ArchiveWorker {
    pub fn new(
        settings: WorkerProcessSettings,
        pool: PgPool,
        storage: Arc<dyn ArchiveStorage>,
        inspector: Arc<dyn ImageInspector>,
    ) -> Self {
        let registry = WorkerRegistry::new(
            pool.clone(),
            settings.worker_name.clone(),
            env!("CARGO_PKG_VERSION").into(),
        );
        let scanner = Arc::new(ScannerCatalog::new(pool.clone()));
        let jobs = JobFinalizer::new(pool.clone());
        let receipts = Arc::new(ReceiptVerificationStore::new(
            pool.clone(),
            settings.archive_uuid,
            settings.lease_seconds,
            settings.max_attempts,
        ));
        let queue = Arc::new(PublicationQueue::new(
            pool.clone(),
            receipts.clone(),
            settings.archive_uuid,
            settings.lease_seconds,
            settings.max_attempts,
        ));
        let publication = Arc::new(PublicationStore::new(pool.clone()));
        let publications = PublicationService::new(
            publication,
            scanner.clone(),
            storage.clone(),
            inspector.clone(),
            settings.max_upload_bytes,
        );
        let verifier = ArchiveVerifier::new(
            receipts.clone(),
            scanner.clone(),
            storage.clone(),
            inspector.clone(),
            settings.max_upload_bytes,
        );
        let binding_checks = BindingCheckSchedule::new(settings.binding_check_seconds);
        let lease_recovery =
            LeaseRecoverySchedule::new(settings.lease_seconds, settings.poll_seconds);
        Self {
            moves: None,
            checks: None,
            chores: Vec::new(),
            settings,
            pool,
            registry,
            scanner,
            queue,
            receipts,
            jobs,
            storage,
            inspector,
            publications,
            verifier,
            worker_id: None,
            presence: None,
            prefer_verification: false,
            failed: None,
            room: true,
            in_doubt: AtomicBool::new(false),
            tidy_at: Instant::now(),
            binding_checks,
            lease_recovery,
        }
    }
    /// Also carries out the requested changes of file names in this archive.
    pub fn with_moves(mut self, files: FilesystemArchive) -> Self {
        self.moves = Some(Moves::new(files));
        self
    }
    /// Also compares a profile's folder with the database before a collection.
    pub fn with_checks(mut self, files: FilesystemArchive) -> Self {
        self.checks = Some(Checks::new(self.pool.clone(), files));
        self
    }
    /// Also compares the whole archive with the database, when the owner asks or planned it.
    pub fn with_library(mut self, files: FilesystemArchive) -> Self {
        let check = LibraryRuns::new(self.pool.clone(), files);
        self.chores.push(Box::new(check));
        self
    }
    pub async fn from_settings(settings: WorkerProcessSettings) -> Result<Self> {
        let database = settings.database.clone();
        let config = tokio::task::spawn_blocking(move || {
            ProtectedDatabaseConfig::from_secret_file(
                &database.dsn_file,
                DatabasePolicy::from(&database),
                DatabaseRole::Runtime,
            )
        })
        .await
        .map_err(|_| Error::unavailable("Database credential reader stopped unexpectedly."))??;
        let pool = connect_pool(&config, 8).await?;
        let files = FilesystemArchive {
            staging_root: settings.staging_root.clone(),
            archive_root: settings.archive_root.clone(),
            archive_uuid: settings.archive_uuid,
            require_mount: true,
        };
        let worker = Self::new(
            settings,
            pool,
            Arc::new(files.clone()),
            Arc::new(NativeImageInspector),
        );
        let worker = worker
            .with_moves(files.clone())
            .with_checks(files.clone())
            .with_library(files);
        Ok(worker)
    }
    pub async fn start(&mut self) -> Result<()> {
        self.verify_readiness(true).await?;
        let cleaned_staging_objects = self.reconcile_terminal_staging().await?;
        let id = self.registry.register().await?;
        self.worker_id = Some(id);
        if self.presence.is_none() {
            match self.registry.take_over(id).await? {
                Some((presence, freed)) => {
                    self.presence = Some(presence);
                    if freed > 0 {
                        tracing::info!(
                            event = "work_taken_back",
                            tasks = freed,
                            stage = "startup",
                            "Work that was cut off goes on at once"
                        );
                    }
                }
                None => tracing::warn!(
                    event = "another_worker",
                    stage = "startup",
                    "Another archive worker of this name may still live"
                ),
            }
        }
        if let Some(moves) = &mut self.moves {
            moves.start(&self.pool, id);
        }
        let (expired, created) = self.queue.reconcile().await?;
        self.lease_recovery.record_success(Instant::now());
        let finalized = self.jobs.finalize_sealed_jobs().await?;
        tracing::info!(
            event = "service_ready",
            expired,
            created,
            finalized,
            files = cleaned_staging_objects,
            stage = "startup",
            "Archive worker is ready"
        );
        self.binding_checks.record_success(Instant::now());
        Ok(())
    }

    pub fn archive_watch(&self) -> ArchiveWatch {
        ArchiveWatch::new(
            self.storage.clone(),
            self.registry.clone(),
            MaintenanceRepository::new(self.pool.clone()),
            ChosenRepository::new(self.pool.clone()),
            self.settings.archive_uuid,
        )
    }

    pub async fn process_one(&mut self) -> Result<bool> {
        let id = self
            .worker_id
            .ok_or_else(|| Error::conflict("Archive worker has not started."))?;
        self.give_back().await?;
        self.verify_binding_if_due().await?;
        self.reconcile_if_due().await?;
        if let Some(moves) = &mut self.moves
            && Instant::now() >= moves.overdue
            && moves.run().await
        {
            return Ok(true);
        }
        if self.prefer_verification {
            if let Some(claim) = self.receipts.claim(id).await? {
                self.prefer_verification = false;
                self.verification(claim).await?;
                return Ok(true);
            }
            if let Some(claim) = self.next_publication(id).await? {
                self.prefer_verification = true;
                self.publication(claim).await?;
                return Ok(true);
            }
        } else {
            if let Some(claim) = self.next_publication(id).await? {
                self.prefer_verification = true;
                self.publication(claim).await?;
                return Ok(true);
            }
            if let Some(claim) = self.receipts.claim(id).await? {
                self.prefer_verification = false;
                self.verification(claim).await?;
                return Ok(true);
            }
        }
        self.jobs.finalize_sealed_jobs().await?;
        self.tidy_if_due().await;
        if let Some(moves) = &mut self.moves {
            return Ok(moves.run().await);
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests;
