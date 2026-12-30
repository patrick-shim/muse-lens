//! Looks whether the archive still answers, beside the work. A NAS that restarts can let every
//! file operation wait without an end or an error. The work then stands still, but the database
//! says that the archive is away, so that nothing new begins and everybody is told why.
//! After a standstill it is also the one who lets the work begin again.
use crate::publishing::admission::admit;
use muselens_core::services::web_views::MaintenanceDesk;
use muselens_core::{Error, Result, photos::media::ArchiveStorage};
use muselens_postgres::{
    base::maintenance::MaintenanceRepository,
    collection::chosen::{ChosenRepository, SAID_EVERY},
    photos::worker::registry::{Away, WorkerRegistry},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{sync::watch, time::timeout};
use uuid::Uuid;

pub struct ArchiveWatch {
    storage: Arc<dyn ArchiveStorage>,
    registry: WorkerRegistry,
    maintenance: MaintenanceRepository,
    chosen: ChosenRepository,
    /// When the database was last told that the archive is there.
    said: Option<Instant>,
    archive: Uuid,
    every: Duration,
    /// An archive that needs longer for one look gives no answer.
    patience: Duration,
}
impl ArchiveWatch {
    pub fn new(
        storage: Arc<dyn ArchiveStorage>,
        registry: WorkerRegistry,
        maintenance: MaintenanceRepository,
        chosen: ChosenRepository,
        archive: Uuid,
    ) -> Self {
        Self {
            storage,
            registry,
            maintenance,
            chosen,
            said: None,
            archive,
            every: Duration::from_secs(15),
            patience: Duration::from_secs(20),
        }
    }
    #[must_use]
    pub fn paced(mut self, every: Duration, patience: Duration) -> Self {
        (self.every, self.patience) = (every, patience);
        self
    }
    /// Whether the database and the archive both answer now.
    pub(crate) async fn all_answer(&self) -> bool {
        let storage = self.storage.clone();
        let archive = self.archive;
        let look = tokio::task::spawn_blocking(move || storage.verify_archive(archive));
        let (database, archive) = tokio::join!(
            timeout(self.patience, self.maintenance.standstill()),
            timeout(self.patience, look)
        );
        matches!(database, Ok(Ok(_))) && matches!(archive, Ok(Ok(Ok(_))))
    }
    pub async fn serve(mut self, mut stopped: watch::Receiver<bool>) {
        while !*stopped.borrow() {
            tokio::select! {
                () = async { tokio::time::sleep(self.every).await; self.look().await } => (),
                _ = stopped.changed() => (),
            }
        }
    }
    /// What fails with an error is the matter of the worker, which looks for itself. One look at
    /// a time, because each one that gets no answer holds a thread.
    async fn look(&mut self) {
        let storage = self.storage.clone();
        let archive = self.archive;
        // A database that is away tells nothing. It is asked again at the next look.
        let starting = matches!(self.maintenance.standstill().await, Ok(Some(word)) if word.start);
        let mut look = tokio::task::spawn_blocking(move || {
            storage.verify_archive(archive)?;
            if starting {
                storage.prove_writable()?;
            }
            Ok(())
        });
        if let Ok(end) = timeout(self.patience, &mut look).await {
            if matches!(end, Ok(Ok(()))) {
                self.is_there().await;
            }
            if starting {
                self.start_again(end.unwrap_or_else(|_| {
                    Err(Error::unavailable("The look at the archive broke down."))
                }))
                .await;
            }
            return;
        }
        tracing::error!(
            event = "archive_silent",
            stage = "archive_availability",
            waited_seconds = self.patience.as_secs(),
            "The archive gives no answer; the work waits for it"
        );
        // Asked again until the database knows it, and as long as the look goes on.
        let there = loop {
            let known = self
                .registry
                .mark_archive_unavailable(self.archive, Away::Unverified)
                .await;
            let wait = if known.is_ok() {
                self.every * 4
            } else {
                self.every
            };
            if let Ok(end) = timeout(wait, &mut look).await {
                break matches!(end, Ok(Ok(())));
            }
        };
        if there
            && admit(&self.registry, &self.storage, self.archive)
                .await
                .is_ok()
        {
            tracing::info!(
                event = "archive_answers",
                stage = "archive_availability",
                "The archive answers again; the work goes on"
            );
        }
    }
    /// Whoever is late with the chosen profiles is not, for as long as nobody could collect.
    async fn is_there(&mut self) {
        if self.said.is_some_and(|said| said.elapsed() < SAID_EVERY) {
            return;
        }
        match self.chosen.there().await {
            Ok(()) => self.said = Some(Instant::now()),
            // Said again at the next look.
            Err(error) => {
                tracing::debug!(event="archive_not_noted",stage="archive_availability",error_type=%error.code,"The database did not note that the archive is there")
            }
        }
    }
    async fn start_again(&self, archive: Result<()>) {
        let done = match archive {
            Ok(()) => match admit(&self.registry, &self.storage, self.archive).await {
                Ok(()) => self.maintenance.over().await,
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };
        match done {
            Ok(true) => tracing::info!(
                event = "maintenance_ended",
                stage = "maintenance",
                "The archive can be written; all work goes on"
            ),
            Ok(false) => (),
            Err(error) => {
                tracing::warn!(event="maintenance_goes_on",stage="maintenance",error_type=%error.code,detail=%error.message,"The work cannot begin yet; the archive is looked at again")
            }
        }
    }
}
