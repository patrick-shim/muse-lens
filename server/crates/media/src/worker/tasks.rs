//! One task: a photo to add or a photo to look at again.
use super::*;

/// A task that failed, and what the database has to know of it.
pub(super) enum Failed {
    Publication(Box<PublicationClaim>, Error, Blame),
    Verification(Box<ArchiveVerificationClaim>, Error, Blame),
}

impl ArchiveWorker {
    /// Gives a failed task back. A database that is busy just then does not hear of it, so the
    /// worker keeps it for its next step. Else the task would wait for the end of its lease, and
    /// that costs the photo a try.
    pub(super) async fn give_back(&mut self) -> Result<()> {
        let Some(failed) = self.failed.take() else {
            return Ok(());
        };
        let told = match &failed {
            Failed::Publication(claim, error, blame) => self.defer(claim, error, *blame).await,
            Failed::Verification(claim, error, blame) => self.fail(claim, error, *blame).await,
        };
        if matches!(&told, Err(error) if error.code == Error::DATABASE_AWAY) {
            self.failed = Some(failed);
        }
        told
    }
    async fn defer(&self, claim: &PublicationClaim, error: &Error, blame: Blame) -> Result<()> {
        match fenced_transition(self.queue.defer(claim, error, blame).await)? {
            Some(state) => {
                tracing::warn!(event="photo_deferred",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,state,error_type=%error.code,stage="publication",blamed=?blame,"Publication task deferred")
            }
            None => {
                tracing::warn!(event="lease_lost",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,stage="publication","Publication defer skipped after lease loss")
            }
        }
        Ok(())
    }
    async fn fail(
        &self,
        claim: &ArchiveVerificationClaim,
        error: &Error,
        blame: Blame,
    ) -> Result<()> {
        let retryable = transient_worker_failure(error);
        let failed = self.receipts.fail(claim, error, retryable, blame).await;
        match fenced_transition(failed)? {
            Some(state) => {
                tracing::warn!(event="photo_not_verified",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,state,error_type=%error.code,stage="archive_verification",blamed=?blame,"Archive verification did not retain media")
            }
            None => {
                tracing::warn!(event="lease_lost",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,stage="archive_verification","Archive verification failure transition skipped after lease loss")
            }
        }
        Ok(())
    }
    /// Something passing went wrong with a photo. A look at the archive tells whose fault it was:
    /// what is away or full fails every photo, and must not use up the tries of this one.
    async fn blame_for<T>(&mut self, result: &Result<T>) -> Blame {
        if !matches!(result, Err(error) if transient_worker_failure(error)) {
            return Blame::Photo;
        }
        if matches!(result, Err(error) if error.code == Error::DATABASE_AWAY) {
            return Blame::Database;
        }
        if !self.has_room().await {
            return Blame::Archive;
        }
        self.in_doubt.store(true, Ordering::Relaxed);
        match self.verify_binding(true).await {
            Err(error) if transient_worker_failure(&error) => {
                self.binding_checks.ask();
                Blame::Archive
            }
            _ => Blame::Photo,
        }
    }
    /// An archive that says nothing about its room is not full. Whether it is there, others look.
    async fn has_room(&mut self) -> bool {
        let storage = self.storage.clone();
        let room = tokio::task::spawn_blocking(move || storage.has_room())
            .await
            .map_or(true, |room| room.unwrap_or(true));
        if room != self.room {
            self.room = room;
            if room {
                tracing::info!(
                    event = "archive_has_room",
                    stage = "publication",
                    "The archive has room again"
                );
            } else {
                tracing::error!(
                    event = "archive_full",
                    stage = "publication",
                    "The archive is full; new photos wait in their queue"
                );
            }
        }
        room
    }
    /// New photos wait while the archive is full. Everything else goes on.
    pub(super) async fn next_publication(
        &mut self,
        worker: Uuid,
    ) -> Result<Option<PublicationClaim>> {
        if !self.has_room().await {
            return Ok(None);
        }
        self.queue.claim(worker).await
    }
    pub(super) async fn publication(&mut self, claim: PublicationClaim) -> Result<()> {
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
        // The lease goes on during the look, which can take long on a storage that hangs.
        let blame = self.blame_for(&result).await;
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
                tracing::error!(event="photo_quarantined",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,state,error_type="publication_integrity",stage="publication","Publication task quarantined after integrity compensation")
            }
            Ok(state) => {
                tracing::info!(event="photo_stored",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,state,stage="publication","Publication task completed")
            }
            Err(error) if lease_lost(&error) => {
                tracing::warn!(event="lease_lost",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,stage="publication","Publication lease was lost")
            }
            Err(error) if transient_worker_failure(&error) => {
                self.failed = Some(Failed::Publication(Box::new(claim), error, blame));
                self.give_back().await?;
            }
            Err(error) => match fenced_transition(self.queue.quarantine(&claim, &error).await)? {
                Some(()) => {
                    tracing::error!(event="photo_quarantined",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,error_type=%error.code,stage="publication","Publication task quarantined")
                }
                None => {
                    tracing::warn!(event="lease_lost",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,stage="publication","Publication quarantine skipped after lease loss")
                }
            },
        }
        Ok(())
    }
    pub(super) async fn verification(&mut self, claim: ArchiveVerificationClaim) -> Result<()> {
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
        let blame = self.blame_for(&result).await;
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
                tracing::error!(event="photo_quarantined",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,state="quarantined",error_type="publication_integrity",stage="archive_verification","Archive verification quarantined after integrity compensation")
            }
            Ok(state) => {
                tracing::info!(event="photo_verified",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,state=state.as_str(),stage="archive_verification","Archive verification completed")
            }
            Err(error) if lease_lost(&error) => {
                tracing::warn!(event="lease_lost",task_id=%claim.scope.task_id,trace_id=%claim.scope.job_id,stage="archive_verification","Archive verification lease was lost")
            }
            Err(error) => {
                self.failed = Some(Failed::Verification(Box::new(claim), error, blame));
                self.give_back().await?;
            }
        }
        Ok(())
    }
}
