//! Is the archive still the right one, and is anything left over from before?
use super::*;

const MIME_TYPES: &[&str] = &[
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/avif",
    "image/heic",
    "image/heif",
];

/// How often a worker without work looks for names to try again and for unfinished files.
const TIDY_EVERY: Duration = Duration::from_secs(10 * 60);

/// The archive answers. It is used when it names this server, or can. It is not when it names
/// another one: this one waits then, until the owner decides.
pub(crate) async fn admit(
    registry: &WorkerRegistry,
    storage: &Arc<dyn ArchiveStorage>,
    archive: Uuid,
) -> Result<()> {
    let stopped = |_| Error::unavailable("Archive readiness worker stopped unexpectedly.");
    let look =
        |storage: Arc<dyn ArchiveStorage>| tokio::task::spawn_blocking(move || storage.owner());
    let owner = look(storage.clone()).await.map_err(stopped)??;
    let (life, mut standing) = registry.admit_archive(archive, owner).await?;
    if standing == Standing::Claims {
        let to = storage.clone();
        tokio::task::spawn_blocking(move || to.belongs_to(life.id))
            .await
            .map_err(stopped)??;
        tracing::info!(
            event = "archive_claimed",
            stage = "archive_availability",
            another = owner.is_some(),
            "The archive names this server now"
        );
        let owner = look(storage.clone()).await.map_err(stopped)??;
        (_, standing) = registry.admit_archive(archive, owner).await?;
    }
    if standing == Standing::Stores {
        return Ok(());
    }
    registry
        .mark_archive_unavailable(archive, Away::OfAnother)
        .await?;
    Err(Error::unavailable(
        "Another server stores its photos in this archive.",
    ))
}

impl ArchiveWorker {
    async fn mark_binding_unavailable(&self) {
        if self
            .registry
            .mark_archive_unavailable(self.settings.archive_uuid, Away::Unverified)
            .await
            .is_err()
        {
            tracing::warn!(
                event = "archive_state_not_kept",
                stage = "archive_availability",
                "Archive availability status could not be updated"
            );
        }
    }
    pub(super) async fn verify_binding(&self, update_archive_status: bool) -> Result<()> {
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
        let in_doubt = self.in_doubt.load(Ordering::Relaxed);
        let result = tokio::task::spawn_blocking(move || {
            storage.verify_archive(uuid)?;
            if in_doubt {
                storage.prove_writable()?;
            }
            Ok(())
        })
        .await
        .map_err(|_| Error::unavailable("Archive readiness worker stopped unexpectedly."))?;
        if result.is_ok() {
            self.in_doubt.store(false, Ordering::Relaxed);
        }
        if update_archive_status {
            match &result {
                Ok(()) => admit(&self.registry, &self.storage, uuid).await?,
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
    pub(super) async fn reconcile_terminal_staging(&self) -> Result<usize> {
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
    pub(super) async fn verify_binding_if_due(&mut self) -> Result<()> {
        if !self.binding_checks.is_due(Instant::now()) {
            return Ok(());
        }
        self.verify_binding(true).await?;
        self.binding_checks.record_success(Instant::now());
        Ok(())
    }
    pub(super) async fn reconcile_if_due(&mut self) -> Result<()> {
        if !self.lease_recovery.is_due(Instant::now()) {
            return Ok(());
        }
        let (expired, created) = self.queue.reconcile().await?;
        let finalized = self.jobs.finalize_sealed_jobs().await?;
        self.lease_recovery.record_success(Instant::now());
        if expired > 0 || created > 0 || finalized > 0 {
            tracing::info!(
                event = "leases_tidied",
                stage = "worker_recovery",
                expired,
                created,
                finalized,
                "Periodic lease reconciliation and job finalization completed"
            );
        }
        Ok(())
    }
    /// Work that nobody waits for. What fails here is tried again at the next time.
    pub(super) async fn tidy_if_due(&mut self) {
        let now = Instant::now();
        if now < self.tidy_at {
            return;
        }
        self.tidy_at = now + TIDY_EVERY;
        // Nothing begins by itself while the owner lets all work stand still.
        let maintenance = MaintenanceRepository::new(self.pool.clone());
        if !matches!(maintenance.standstill().await, Ok(None)) {
            return;
        }
        match self.queue.after_clock_set_back().await {
            Ok(0) => (),
            Ok(tasks) => tracing::warn!(
                event = "clock_set_back",
                stage = "tidying",
                tasks,
                "The clock of the database was set back; what waited for the wrong time goes on"
            ),
            Err(error) => {
                tracing::warn!(event="tidying_later",stage="tidying",error_type=%error.code,"Tidying is done later")
            }
        }
        let asked = match &self.moves {
            Some(moves) => moves.ask_again().await,
            None => Ok(0),
        };
        let storage = self.storage.clone();
        let cleared = tokio::task::spawn_blocking(move || storage.clear_unfinished())
            .await
            .unwrap_or_else(|_| Err(Error::unavailable("Tidying stopped unexpectedly.")));
        // Photos that are in the archive, whose copy here could not be removed at that moment.
        let kept = self.reconcile_terminal_staging().await;
        let cleared = cleared.and_then(|files| kept.map(|more| files + more));
        match (asked, cleared) {
            (Ok(0), Ok(0)) => (),
            (Ok(names), Ok(files)) => {
                tracing::info!(
                    event = "tidied",
                    stage = "tidying",
                    names,
                    files,
                    "Names are tried again, and files that nobody needs were removed"
                )
            }
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!(event="tidying_later",stage="tidying",error_type=%error.code,"Tidying is done later")
            }
        }
    }
}
