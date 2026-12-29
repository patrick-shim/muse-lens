//! The way back to the release before, when the new one does not work or a pass was cut off.
use super::*;

impl Updater<'_> {
    /// Start the previous version again. Without a `problem` nobody is to blame, for
    /// example after a power failure, and the release gets another try.
    pub(super) async fn go_back(
        &self,
        memory: &mut Memory,
        step: &Step,
        problem: Option<UpdateProblem>,
    ) -> Result<()> {
        let old = self.release(step.from.build);
        let new = self.release(step.to.build);
        let restored = async {
            match self.host.database().await {
                Ok(present) if present != step.database_before => {
                    self.host.stop(&new).await?;
                    // The way back is part of the release that made the change.
                    let back = changes_between(&new, &present, &step.database_before)
                        .ok_or_else(|| Error::conflict("The release has no way back."))?;
                    for change in back {
                        self.host.change_database(&change).await?;
                    }
                }
                Err(error) if step.database_before != step.database_after => return Err(error),
                _ => {}
            }
            // A trial had put its own there, which knows the other database only.
            let program = old.join("bin/muselens-ops");
            let published = program.with_extension("published");
            if published.is_file() {
                fs::rename(&published, &program).map_err(|_| {
                    Error::unavailable("The published program could not be put back.")
                })?;
            }
            if !self.host.works(&old, &step.from.version).await {
                self.host.start(&old).await?;
            }
            if self.host.works(&old, &step.from.version).await {
                Ok(())
            } else {
                Err(Error::unavailable("The previous version does not answer."))
            }
        }
        .await;
        match restored {
            Ok(()) => {
                point_to(
                    &self.home.join("current"),
                    &format!("releases/{}", step.from.build),
                )?;
                memory.went_back(step, problem);
                // Without a problem it goes on soon, and the owner agreed already.
                if problem.is_some() {
                    self.shelf().forget_answers();
                }
            }
            Err(error) => {
                tracing::error!(event="previous_version_failed",error_type=%error.code,detail=%error.message,"The previous version could not be started");
                memory.report(UpdateProblem::NeedsHelp, Some(step.to.build));
            }
        }
        memory.save(&self.updates())
    }

    /// The last pass ended in the middle of a replacement.
    pub(super) async fn settle(&self, memory: &mut Memory, step: Step) -> Result<()> {
        let new = self.release(step.to.build);
        let old = self.release(step.from.build);
        let deadline = tokio::time::Instant::now() + self.patience.settle;
        loop {
            if self.host.works(&new, &step.to.version).await {
                return self.finish(memory, &step).await;
            }
            let decided = self.host.works(&old, &step.from.version).await;
            if decided || tokio::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(self.patience.ask_every).await;
        }
        let again = memory.needs_help();
        // Twice in the middle of the same release is not a coincidence any more.
        let problem =
            (again || memory.interrupted_before(step.to.build)).then_some(UpdateProblem::WentBack);
        self.go_back(memory, &step, problem).await?;
        self.tell(memory, UpdateState::UpToDate, None)
    }
}
