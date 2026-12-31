//! Puts a release in the place of the running one, once nobody collects and a backup is made.
use super::*;

impl Updater<'_> {
    pub(super) async fn install_when_possible(
        &self,
        memory: &mut Memory,
        candidate: &Candidate,
        server: &ServerPart,
    ) -> Result<()> {
        let manifest = &candidate.manifest;
        let build = server.build;
        let release = self.release(build);
        let present = self.host.database().await?;
        let changes = match changes_between(&release, &present, &manifest.database) {
            Some(changes) => changes,
            None => {
                memory.refuse(build, UpdateProblem::NotFitting);
                memory.save(&self.updates())?;
                return self.tell(memory, UpdateState::UpToDate, Some(server));
            }
        };
        // Beside a trial of `scripts/try-server.sh` the database can be another one than that of
        // the version to go back to.
        let changing = !changes.is_empty();
        let before = self
            .known_database(memory.installed.build)
            .unwrap_or_else(|| present.clone());
        if before != present && changes_between(&release, &manifest.database, &before).is_none() {
            memory.refuse(build, UpdateProblem::NotFitting);
            memory.save(&self.updates())?;
            return self.tell(memory, UpdateState::UpToDate, Some(server));
        }
        if changing && self.shelf().agreed() != Some(build) {
            return self.tell_next(memory, UpdateState::WaitingForOwner, server, true);
        }
        if let Err(error) = self.host.load(&release, build).await {
            tracing::error!(event="update_not_prepared",error_type=%error.code,detail=%error.message,"The new version could not be prepared");
            memory.report(UpdateProblem::NotFitting, Some(build));
            memory.save(&self.updates())?;
            return self.tell(memory, UpdateState::UpToDate, Some(server));
        }

        // Without a database change the backup may come before the wait, so that new work
        // is held back for less than a minute.
        if !changing && !self.backed_up(memory, build).await? {
            return self.tell(memory, UpdateState::UpToDate, Some(server));
        }
        memory.prepared_after_all(build);
        if !self.wait_for_work(memory, server, changing).await? {
            return Ok(());
        }

        let step = Step {
            from: memory.installed.clone(),
            to: Installed {
                version: server.version.clone(),
                build,
            },
            database_before: before,
            database_after: manifest.database.clone(),
            release: Some(manifest.number()).filter(|number| *number != build),
        };
        self.tell_next(memory, UpdateState::Installing, server, changing)?;
        memory.step = Some(step.clone());
        memory.save(&self.updates())?;
        match self.replace(&step, &changes).await {
            Ok(()) => self.finish(memory, &step).await,
            Err(problem) => {
                self.go_back(memory, &step, Some(problem)).await?;
                self.tell(memory, UpdateState::UpToDate, Some(server))
            }
        }
    }

    pub(super) async fn backed_up(&self, memory: &mut Memory, build: i64) -> Result<bool> {
        let now = Utc::now();
        let recent = |at: DateTime<Utc>, hours: i64| (now - at).num_hours() < hours;
        if let Some(prepared) = &memory.prepared
            && prepared.build == build
        {
            if prepared.backed_up && recent(prepared.at, BACKUP_HOURS) {
                return Ok(true);
            }
            if !prepared.backed_up && recent(prepared.at, BACKUP_AGAIN_HOURS) {
                return Ok(false);
            }
        }
        let made = self.host.back_up(false).await;
        if let Err(error) = &made {
            tracing::error!(event="backup_failed",error_type=%error.code,detail=%error.message,"The backup before the update failed");
            memory.report(UpdateProblem::BackupFailed, Some(build));
        }
        memory.prepared = Some(Prepared {
            build,
            backed_up: made.is_ok(),
            at: now,
        });
        memory.save(&self.updates())?;
        Ok(made.is_ok())
    }

    /// Hold new work back and wait for the running work, for a while.
    pub(super) async fn wait_for_work(
        &self,
        memory: &mut Memory,
        server: &ServerPart,
        changing: bool,
    ) -> Result<bool> {
        let build = server.build;
        let since = match memory.held {
            Some((held, since)) if held == build => since,
            _ => Utc::now(),
        };
        let waited = Utc::now() - since;
        if waited.num_hours() >= HOLD_AGAIN_HOURS {
            memory.held = Some((build, Utc::now()));
        } else if waited.num_minutes() >= HOLD_MINUTES {
            // One look without holding anything back.
            self.tell(memory, UpdateState::UpToDate, Some(server))?;
            return self.host.idle().await;
        } else {
            memory.held = Some((build, since));
        }
        memory.save(&self.updates())?;
        let deadline = tokio::time::Instant::now() + self.patience.work;
        loop {
            // Told again each time: the server holds work back only for a living updater.
            self.tell_next(memory, UpdateState::WaitingForWork, server, changing)?;
            // A claim that was already on its way when the server read the note above.
            tokio::time::sleep(self.patience.ask_every).await;
            if self.host.idle().await? {
                return Ok(true);
            }
            if tokio::time::Instant::now() >= deadline {
                return Ok(false);
            }
        }
    }

    pub(super) async fn replace(
        &self,
        step: &Step,
        changes: &[PathBuf],
    ) -> std::result::Result<(), UpdateProblem> {
        let failed = |what: &str, error: Error| {
            tracing::error!(event="update_step_failed",error_type=%error.code,detail=%error.message,"{what}");
        };
        let release = self.release(step.to.build);
        if !changes.is_empty() {
            let stopped = self.host.stop(&self.release(step.from.build)).await;
            if let Err(error) = stopped {
                failed("The server could not be stopped", error);
                return Err(UpdateProblem::WentBack);
            }
            if let Err(error) = self.host.back_up(true).await {
                failed("The backup before the database change failed", error);
                return Err(UpdateProblem::BackupFailed);
            }
            for change in changes {
                if let Err(error) = self.host.change_database(change).await {
                    failed("The database change failed", error);
                    return Err(UpdateProblem::WentBack);
                }
            }
            if !matches!(self.host.database().await, Ok(now) if now == step.database_after) {
                tracing::error!(
                    event = "update_step_failed",
                    error_type = "wrong_schema",
                    "The changed database is not what the release needs"
                );
                return Err(UpdateProblem::WentBack);
            }
        }
        if let Err(error) = self.host.start(&release).await {
            failed("The new version did not start", error);
            return Err(UpdateProblem::WentBack);
        }
        if !self.host.works(&release, &step.to.version).await {
            tracing::error!(
                event = "update_step_failed",
                error_type = "no_answer",
                "The new version started but does not answer as it should"
            );
            return Err(UpdateProblem::WentBack);
        }
        Ok(())
    }

    pub(super) async fn finish(&self, memory: &mut Memory, step: &Step) -> Result<()> {
        let build = step.to.build;
        point_to(&self.home.join("current"), &format!("releases/{build}"))?;
        let release = self.release(build);
        let recorded = self
            .host
            .record(&release, &step.to, &step.database_after)
            .await;
        if let Err(error) = recorded {
            // The next release writes its own. The server does not read it.
            tracing::warn!(event="version_not_recorded",error_type=%error.code,detail=%error.message,"The version in the database is the old one");
        }
        memory.finished(step, self.stock(memory, step.release.unwrap_or(build)));
        memory.save(&self.updates())?;
        self.shelf().forget_answers();
        self.tell(memory, UpdateState::UpToDate, None)?;
        self.tidy(memory).await;
        tracing::info!(
            event = "server_updated",
            build = step.to.build,
            became = step.to.version,
            "The server runs the new version"
        );
        Ok(())
    }
}
