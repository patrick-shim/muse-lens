//! Process composition, fair queues and independent lease heartbeats.
use crate::{
    checks::Checks,
    mover::{DatabaseJournal, Mover, Outcome},
};
use crate::{
    decoder::NativeImageInspector,
    resilience::{
        BindingCheckSchedule, LeaseRecoverySchedule, fenced_transition, lease_guarded, lease_lost,
        transient_worker_failure,
    },
    storage::{FilesystemArchive, staged_ready_keys, verify_staging_root},
    workflow::{ArchiveVerifier, PublicationService},
};
use muselens_core::limits::writer_retry;
use muselens_core::{
    Error, Result,
    media::{
        ArchiveStorage, ArchiveVerificationClaim, ImageInspector, PublicationClaim, ReceiptState,
    },
    retry::Backoff,
    settings::WorkerProcessSettings,
};
use muselens_postgres::compact_moves::ArchiveMoves;
use muselens_postgres::{
    connection::{DatabasePolicy, DatabaseRole, ProtectedDatabaseConfig, connect_pool},
    schema,
    worker::{
        jobs::JobFinalizer, publication::PublicationStore, queue::PublicationQueue,
        receipts::ReceiptVerificationStore, registry::WorkerRegistry, scanner::ScannerCatalog,
    },
};
use sqlx::PgPool;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    ops::AsyncFnMut,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::watch;
use uuid::Uuid;

const MIME_TYPES: &[&str] = &[
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/avif",
    "image/heic",
    "image/heif",
];

fn bounded_event_code(code: &str) -> String {
    let value = code
        .chars()
        .take(64)
        .filter(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
        .collect::<String>();
    if value.is_empty() {
        "internal_error".into()
    } else {
        value
    }
}

fn fatal_event(code: &str, message: &str) -> String {
    serde_json::json!({
        "timestamp": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        "level": "ERROR",
        "fields": {
            "message": message,
            "stage": "runtime",
            "code": bounded_event_code(code),
        }
    })
    .to_string()
}

pub fn invalid_command_event() -> String {
    fatal_event("invalid_command", "Worker command line is invalid")
}

pub fn runtime_failure_event(error: &Error) -> String {
    fatal_event(&error.code, "Archive worker failed")
}

pub fn command_arguments(values: impl IntoIterator<Item = OsString>) -> Result<Vec<String>> {
    values
        .into_iter()
        .map(|value| {
            value
                .into_string()
                .map_err(|_| Error::invalid("A worker command argument is not valid UTF-8."))
        })
        .collect()
}

fn worker_environment(
    values: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<BTreeMap<String, String>> {
    let mut result = BTreeMap::new();
    for (key, value) in values {
        let key = match key.into_string() {
            Ok(key) => key,
            Err(key) if key.to_string_lossy().starts_with("MUSELENS_") => {
                return Err(Error::invalid(
                    "A worker configuration name is not valid UTF-8.",
                ));
            }
            Err(_) => continue,
        };
        if key.starts_with("MUSELENS_") {
            let value = value
                .into_string()
                .map_err(|_| Error::invalid("A worker configuration value is not valid UTF-8."))?;
            result.insert(key, value);
        }
    }
    Ok(result)
}

/// How long an open change of a file name waits at most while photos keep arriving.
const MOVE_AT_LEAST: Duration = Duration::from_secs(30);

/// The archive writer of this worker for changes of names. Its errors never stop the
/// worker: the intent stays open and is continued.
struct Moves {
    files: FilesystemArchive,
    mover: Option<Arc<Mover<FilesystemArchive, DatabaseJournal>>>,
    retry: Backoff,
    not_before: Instant,
    overdue: Instant,
}
impl Moves {
    fn new(files: FilesystemArchive) -> Self {
        let now = Instant::now();
        Self {
            files,
            mover: None,
            retry: writer_retry(),
            not_before: now,
            overdue: now,
        }
    }
    fn start(&mut self, pool: &PgPool, worker: Uuid) {
        let journal = DatabaseJournal::new(ArchiveMoves::new(pool.clone()), worker);
        self.mover = Some(Arc::new(Mover::new(self.files.clone(), journal)));
    }
    /// True when it worked on an intent.
    async fn run(&mut self) -> bool {
        let Some(mover) = self
            .mover
            .clone()
            .filter(|_| Instant::now() >= self.not_before)
        else {
            return false;
        };
        let result = mover.run().await;
        let now = Instant::now();
        self.overdue = now + MOVE_AT_LEAST;
        match result {
            Ok(outcome) => {
                self.retry.reset();
                match outcome {
                    Outcome::Idle => return false,
                    Outcome::Done(id) => {
                        tracing::info!(task_id=%id,stage="archive_move","The file has its new name");
                    }
                    Outcome::Stopped(id, problem) => {
                        tracing::warn!(task_id=%id,code=problem.code(),stage="archive_move","The file keeps its name");
                    }
                    Outcome::Lost(id) => {
                        tracing::warn!(task_id=%id,code="worker_lease_lost",stage="archive_move","Another program continues this change");
                    }
                }
                true
            }
            Err(error) => {
                let delay = self.retry.next_delay();
                self.not_before = now + delay;
                tracing::warn!(code=%error.code,stage="archive_move",retry_delay_seconds=delay.as_secs(),"The change of a file name is continued later");
                false
            }
        }
    }
}

pub struct ArchiveWorker {
    moves: Option<Moves>,
    checks: Option<Checks>,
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
    prefer_verification: bool,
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
            prefer_verification: false,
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
    pub async fn from_settings(settings: WorkerProcessSettings) -> Result<Self> {
        schema::verify_database_selection(&settings.database.database)?;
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
        let worker = worker.with_moves(files.clone()).with_checks(files);
        Ok(worker)
    }
    async fn mark_binding_unavailable(&self) {
        if self
            .registry
            .mark_archive_unavailable(self.settings.archive_uuid)
            .await
            .is_err()
        {
            tracing::warn!(
                stage = "archive_availability",
                "Archive availability status could not be updated"
            );
        }
    }
    async fn verify_binding(&self, update_archive_status: bool) -> Result<()> {
        let registration = match self
            .registry
            .archive_registration(self.settings.archive_uuid)
            .await
        {
            Ok(registration) => registration,
            Err(error) => {
                if update_archive_status && !transient_worker_failure(&error) {
                    self.mark_binding_unavailable().await;
                }
                return Err(error);
            }
        };
        if let Err(error) = self
            .scanner
            .verify_contract(&registration.storage_location_key)
            .await
        {
            if update_archive_status && !transient_worker_failure(&error) {
                self.mark_binding_unavailable().await;
            }
            return Err(error);
        }
        let storage = self.storage.clone();
        let uuid = self.settings.archive_uuid;
        let result = tokio::task::spawn_blocking(move || storage.verify_archive(uuid))
            .await
            .map_err(|_| Error::unavailable("Archive readiness worker stopped unexpectedly."))?;
        if update_archive_status {
            match &result {
                Ok(()) => {
                    self.registry
                        .mark_archive_healthy(self.settings.archive_uuid)
                        .await?;
                }
                Err(_) => self.mark_binding_unavailable().await,
            }
        }
        result
    }
    pub async fn verify_readiness(&self, update_archive_status: bool) -> Result<()> {
        schema::verify(&self.pool).await?;
        let staging_root = self.settings.staging_root.clone();
        tokio::task::spawn_blocking(move || verify_staging_root(&staging_root))
            .await
            .map_err(|_| Error::unavailable("Staging readiness worker stopped unexpectedly."))??;
        self.verify_binding(update_archive_status).await?;
        let inspector = self.inspector.clone();
        let types = MIME_TYPES
            .iter()
            .map(|v| (*v).to_owned())
            .collect::<Vec<_>>();
        tokio::task::spawn_blocking(move || inspector.validate_support(&types))
            .await
            .map_err(|_| Error::unavailable("Codec readiness worker stopped unexpectedly."))??;
        Ok(())
    }
    pub async fn start(&mut self) -> Result<()> {
        self.verify_readiness(true).await?;
        let cleaned_staging_objects = self.reconcile_terminal_staging().await?;
        let id = self.registry.register().await?;
        self.worker_id = Some(id);
        if let Some(moves) = &mut self.moves {
            moves.start(&self.pool, id);
        }
        let (expired, created) = self.queue.reconcile().await?;
        self.lease_recovery.record_success(Instant::now());
        let finalized = self.jobs.finalize_sealed_jobs().await?;
        tracing::info!(
            expired,
            created,
            finalized,
            cleaned_staging_objects,
            stage = "startup",
            "Archive worker is ready"
        );
        self.binding_checks.record_success(Instant::now());
        Ok(())
    }

    async fn reconcile_terminal_staging(&self) -> Result<usize> {
        let root = self.settings.staging_root.clone();
        let keys = tokio::task::spawn_blocking(move || staged_ready_keys(&root))
            .await
            .map_err(|_| {
                Error::unavailable("Staging reconciliation worker stopped unexpectedly.")
            })??;
        let mut cleaned = 0_usize;
        for keys in keys.chunks(256) {
            let retained = self.queue.retained_staging_keys(keys).await?;
            let storage = self.storage.clone();
            cleaned += tokio::task::spawn_blocking(move || {
                for key in &retained {
                    storage.remove_staged(key)?;
                }
                Ok::<usize, Error>(retained.len())
            })
            .await
            .map_err(|_| Error::unavailable("Staging cleanup worker stopped unexpectedly."))??;
        }
        Ok(cleaned)
    }

    async fn verify_binding_if_due(&mut self) -> Result<()> {
        if !self.binding_checks.is_due(Instant::now()) {
            return Ok(());
        }
        self.verify_binding(true).await?;
        self.binding_checks.record_success(Instant::now());
        Ok(())
    }

    async fn reconcile_if_due(&mut self) -> Result<()> {
        if !self.lease_recovery.is_due(Instant::now()) {
            return Ok(());
        }
        let (expired, created) = self.queue.reconcile().await?;
        let finalized = self.jobs.finalize_sealed_jobs().await?;
        self.lease_recovery.record_success(Instant::now());
        if expired > 0 || created > 0 || finalized > 0 {
            tracing::info!(
                stage = "worker_recovery",
                expired,
                created,
                finalized,
                "Periodic lease reconciliation and job finalization completed"
            );
        }
        Ok(())
    }
    async fn publication(&self, claim: PublicationClaim) -> Result<()> {
        let (stop, mut stopped) = watch::channel(false);
        let queue = self.queue.clone();
        let lease = claim.clone();
        let seconds = (self.settings.lease_seconds / 3).max(5);
        let heartbeat = tokio::spawn(async move {
            loop {
                tokio::select! {_ = tokio::time::sleep(Duration::from_secs(u64::from(seconds)))=>{queue.heartbeat(&lease).await?;},changed=stopped.changed()=>{if changed.is_err() || *stopped.borrow(){return Ok::<(),Error>(());}}}
            }
        });
        let result = self.publications.process(&claim).await;
        let _ = stop.send(true);
        let heart = heartbeat.await.map_err(|_| {
            Error::lease(
                "worker_lease_lost",
                "Publication heartbeat stopped unexpectedly.",
            )
        })?;
        let result = lease_guarded(result, heart);
        match result {
            Ok(state) if state == "quarantined" => {
                tracing::error!(task_id=%claim.scope.task_id,state,code="publication_integrity",stage="publication","Publication task quarantined after integrity compensation")
            }
            Ok(state) => {
                tracing::info!(task_id=%claim.scope.task_id,state,stage="publication","Publication task completed")
            }
            Err(error) if lease_lost(&error) => {
                tracing::warn!(task_id=%claim.scope.task_id,stage="publication","Publication lease was lost")
            }
            Err(error) if transient_worker_failure(&error) => {
                match fenced_transition(self.queue.defer(&claim, &error).await)? {
                    Some(state) => {
                        tracing::warn!(task_id=%claim.scope.task_id,state,code=%error.code,stage="publication","Publication task deferred")
                    }
                    None => {
                        tracing::warn!(task_id=%claim.scope.task_id,code="worker_lease_lost",stage="publication","Publication defer skipped after lease loss")
                    }
                }
            }
            Err(error) => match fenced_transition(self.queue.quarantine(&claim, &error).await)? {
                Some(()) => {
                    tracing::error!(task_id=%claim.scope.task_id,code=%error.code,stage="publication","Publication task quarantined")
                }
                None => {
                    tracing::warn!(task_id=%claim.scope.task_id,code="worker_lease_lost",stage="publication","Publication quarantine skipped after lease loss")
                }
            },
        }
        Ok(())
    }
    async fn verification(&self, claim: ArchiveVerificationClaim) -> Result<()> {
        let (stop, mut stopped) = watch::channel(false);
        let receipts = self.receipts.clone();
        let lease = claim.clone();
        let seconds = (self.settings.lease_seconds / 3).max(5);
        let heartbeat = tokio::spawn(async move {
            loop {
                tokio::select! {_ = tokio::time::sleep(Duration::from_secs(u64::from(seconds)))=>{receipts.heartbeat(&lease).await?;},changed=stopped.changed()=>{if changed.is_err() || *stopped.borrow(){return Ok::<(),Error>(());}}}
            }
        });
        let result = self.verifier.process(&claim).await;
        let _ = stop.send(true);
        let heart = heartbeat.await.map_err(|_| {
            Error::lease(
                "worker_lease_lost",
                "Archive verification heartbeat stopped unexpectedly.",
            )
        })?;
        let result = lease_guarded(result, heart);
        match result {
            Ok(ReceiptState::Quarantined) => {
                tracing::error!(task_id=%claim.scope.task_id,state="quarantined",code="publication_integrity",stage="archive_verification","Archive verification quarantined after integrity compensation")
            }
            Ok(state) => {
                tracing::info!(task_id=%claim.scope.task_id,state=state.as_str(),stage="archive_verification","Archive verification completed")
            }
            Err(error) if lease_lost(&error) => {
                tracing::warn!(task_id=%claim.scope.task_id,stage="archive_verification","Archive verification lease was lost")
            }
            Err(error) => {
                let retryable = transient_worker_failure(&error);
                match fenced_transition(self.receipts.fail(&claim, &error, retryable).await)? {
                    Some(state) => {
                        tracing::warn!(task_id=%claim.scope.task_id,state,code=%error.code,stage="archive_verification","Archive verification did not retain media")
                    }
                    None => {
                        tracing::warn!(task_id=%claim.scope.task_id,code="worker_lease_lost",stage="archive_verification","Archive verification failure transition skipped after lease loss")
                    }
                }
            }
        }
        Ok(())
    }
    pub async fn process_one(&mut self) -> Result<bool> {
        let id = self
            .worker_id
            .ok_or_else(|| Error::conflict("Archive worker has not started."))?;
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
            if let Some(claim) = self.queue.claim(id).await? {
                self.prefer_verification = true;
                self.publication(claim).await?;
                return Ok(true);
            }
        } else {
            if let Some(claim) = self.queue.claim(id).await? {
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
        if let Some(moves) = &mut self.moves {
            return Ok(moves.run().await);
        }
        Ok(false)
    }
}

async fn wait_for_shutdown(
    mut terminate: tokio::signal::unix::Signal,
    mut interrupt: tokio::signal::unix::Signal,
) {
    let received = tokio::select! {
        received = terminate.recv() => received,
        received = interrupt.recv() => received,
    };
    if received.is_none() {
        tracing::error!(code = "shutdown_signal_stream_closed");
        std::future::pending::<()>().await;
    }
}

async fn start_until_ready(
    mut start: impl AsyncFnMut() -> Result<()>,
    stopped: &mut watch::Receiver<bool>,
    backoff: &mut Backoff,
) -> Result<bool> {
    while !*stopped.borrow() {
        // Keep ownership of an in-flight archive check until it finishes.
        match start().await {
            Ok(()) => return Ok(!*stopped.borrow()),
            Err(error) if transient_worker_failure(&error) => {
                let delay = backoff.next_delay();
                tracing::warn!(
                    stage = "startup",
                    code = %error.code,
                    consecutive_failures = backoff.failures(),
                    retry_delay_seconds = delay.as_secs(),
                    "Transient worker startup failure; retrying in process"
                );
                tokio::select! {
                    _ = tokio::time::sleep(delay) => (),
                    changed = stopped.changed() => {
                        if changed.is_err() {
                            return Ok(false);
                        }
                    },
                };
            }
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

pub async fn run(healthcheck: bool) -> Result<()> {
    let environment = worker_environment(std::env::vars_os())?;
    let settings = WorkerProcessSettings::from_map(&environment)?;
    let logs = muselens_core::settings::logs_folder(&environment)?.filter(|_| !healthcheck);
    muselens_logs::start("worker", &settings.log_level, logs.as_deref())
        .map_err(|_| Error::internal("Worker logging could not initialize."))?;
    let seconds = settings.poll_seconds;
    let retry_max_seconds = settings.retry_max_seconds;
    let mut worker = ArchiveWorker::from_settings(settings).await?;
    if healthcheck {
        worker.verify_readiness(false).await?;
        return Ok(());
    }
    let terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|_| Error::unavailable("Worker shutdown signal could not initialize."))?;
    let interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        .map_err(|_| Error::unavailable("Worker interrupt signal could not initialize."))?;
    let (stop, mut stopped) = watch::channel(false);
    let signals = tokio::spawn(async move {
        wait_for_shutdown(terminate, interrupt).await;
        let _ = stop.send(true);
    });
    let mut backoff = Backoff::new(
        Duration::from_secs(u64::from(seconds)),
        Duration::from_secs(u64::from(retry_max_seconds)),
    );
    let started =
        match start_until_ready(async || worker.start().await, &mut stopped, &mut backoff).await {
            Ok(started) => started,
            Err(error) => {
                signals.abort();
                return Err(error);
            }
        };
    backoff.reset();
    let checks = match (worker.checks.take(), worker.worker_id) {
        (Some(checks), Some(id)) if started => {
            let wait = Duration::from_secs(u64::from(seconds));
            Some(tokio::spawn(checks.serve(id, wait, stopped.clone())))
        }
        _ => None,
    };
    while started && !*stopped.borrow() {
        match worker.process_one().await {
            Ok(processed) => {
                backoff.reset();
                if !processed {
                    tokio::select! {_ = tokio::time::sleep(Duration::from_secs(u64::from(seconds)))=>(),_ = stopped.changed()=>()};
                }
            }
            Err(error) if transient_worker_failure(&error) => {
                let delay = backoff.next_delay();
                tracing::warn!(
                    stage = "worker_cycle",
                    code = %error.code,
                    consecutive_failures = backoff.failures(),
                    retry_delay_seconds = delay.as_secs(),
                    "Transient worker cycle failure; retrying in process"
                );
                tokio::select! {_ = tokio::time::sleep(delay)=>(),_ = stopped.changed()=>()};
            }
            Err(error) => {
                tracing::error!(
                    stage = "worker_cycle",
                    code = %error.code,
                    "Permanent worker cycle failure; stopping fail closed"
                );
                return Err(error);
            }
        }
    }
    // A check that is not finished is done again by the next worker.
    if let Some(checks) = checks {
        checks.abort();
    }
    signals
        .await
        .map_err(|_| Error::internal("Shutdown signal task failed."))?;
    tracing::info!(stage = "shutdown", "Archive worker stopped cleanly");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        command_arguments, invalid_command_event, runtime_failure_event, start_until_ready,
        worker_environment,
    };
    use muselens_core::{Error, ErrorKind, retry::Backoff};
    use std::{ffi::OsString, time::Duration};
    use tokio::sync::{Notify, watch};

    #[tokio::test]
    async fn startup_retries_transient_failures_on_the_same_operation() {
        let (_stop, mut stopped) = watch::channel(false);
        let mut attempts = 0;
        let mut backoff = Backoff::new(Duration::ZERO, Duration::ZERO);
        let ready = start_until_ready(
            async || {
                attempts += 1;
                if attempts < 3 {
                    Err(Error::unavailable("Fixture archive is unavailable."))
                } else {
                    Ok(())
                }
            },
            &mut stopped,
            &mut backoff,
        )
        .await
        .unwrap();
        assert!(ready);
        assert_eq!(attempts, 3);
        assert_eq!(backoff.failures(), 2);
    }

    #[tokio::test]
    async fn permanent_startup_failure_is_returned_without_retry() {
        let (_stop, mut stopped) = watch::channel(false);
        let mut attempts = 0;
        let error = start_until_ready(
            async || {
                attempts += 1;
                Err(Error::conflict("Fixture archive identity is invalid."))
            },
            &mut stopped,
            &mut Backoff::new(Duration::ZERO, Duration::ZERO),
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Conflict);
        assert_eq!(attempts, 1);
    }

    #[tokio::test]
    async fn shutdown_interrupts_startup_backoff_without_another_attempt() {
        let (stop, mut stopped) = watch::channel(false);
        let mut attempts = 0;
        let ready = tokio::time::timeout(
            Duration::from_secs(1),
            start_until_ready(
                async || {
                    attempts += 1;
                    stop.send(true).unwrap();
                    Err(Error::unavailable("Fixture archive is unavailable."))
                },
                &mut stopped,
                &mut Backoff::new(Duration::from_secs(3600), Duration::from_secs(3600)),
            ),
        )
        .await
        .expect("Shutdown must interrupt the hour-long retry wait")
        .unwrap();
        assert!(!ready);
        assert_eq!(attempts, 1);
    }

    #[tokio::test]
    async fn stopped_startup_dispatches_no_archive_operation() {
        let (_stop, mut stopped) = watch::channel(true);
        let mut attempts = 0;
        let ready = start_until_ready(
            async || {
                attempts += 1;
                Ok(())
            },
            &mut stopped,
            &mut Backoff::new(Duration::ZERO, Duration::ZERO),
        )
        .await
        .unwrap();
        assert!(!ready);
        assert_eq!(attempts, 0);
    }

    #[tokio::test]
    async fn shutdown_keeps_an_in_flight_startup_owned_until_completion() {
        let (stop, mut stopped) = watch::channel(false);
        let entered = Notify::new();
        let release = Notify::new();
        let mut completed = false;
        let mut backoff = Backoff::new(Duration::ZERO, Duration::ZERO);
        let start = start_until_ready(
            async || {
                entered.notify_one();
                release.notified().await;
                completed = true;
                Ok(())
            },
            &mut stopped,
            &mut backoff,
        );
        let shutdown = async {
            entered.notified().await;
            stop.send(true).unwrap();
            tokio::task::yield_now().await;
            release.notify_one();
        };
        let (ready, ()) = tokio::join!(start, shutdown);
        assert!(!ready.unwrap());
        assert!(completed);
    }

    #[test]
    fn fatal_events_are_single_bounded_json_records_without_private_messages() {
        let secret = "private path and database detail";
        let error = Error::new(ErrorKind::Internal, format!("{}!", "x".repeat(100)), secret);
        let line = runtime_failure_event(&error);
        assert!(!line.contains('\n'));
        assert!(!line.contains(secret));
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["level"], "ERROR");
        assert_eq!(value["fields"]["stage"], "runtime");
        assert!(value["fields"]["code"].as_str().unwrap().len() <= 64);

        let usage: serde_json::Value = serde_json::from_str(&invalid_command_event()).unwrap();
        assert_eq!(usage["fields"]["code"], "invalid_command");
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_process_input_is_rejected_without_panicking() {
        use std::os::unix::ffi::OsStringExt;

        assert!(command_arguments([OsString::from_vec(vec![0xff])]).is_err());
        assert!(
            worker_environment([(
                OsString::from("MUSELENS_LOG_LEVEL"),
                OsString::from_vec(vec![0xff]),
            )])
            .is_err()
        );

        let ignored = worker_environment([(
            OsString::from_vec(vec![0xff]),
            OsString::from_vec(vec![0xff]),
        )])
        .unwrap();
        assert!(ignored.is_empty());
    }
}
