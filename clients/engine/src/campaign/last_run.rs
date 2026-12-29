//! The last run of this app, when it ended without a goodbye: the app was killed, or the power
//! went. The server would keep its place for up to two minutes. This process holds the lock of
//! the runs and works on nothing now, so that run cannot be alive, and it is handed back exactly
//! as by a stop. Whatever of it is still on its way is refused by the server from then on.
use super::*;
use crate::records::journal::LastRun;

impl Runner {
    /// Whether the server let the last run go just now. If not, its time has to be waited for.
    /// Asked between two jobs only.
    pub(super) async fn end_last_run(&self) -> Result<bool> {
        let ended = self.hand_back_last_run().await;
        self.cancel.check()?;
        Ok(ended.unwrap_or(false))
    }
    /// The last run may be of a job that was put aside since. The server would then take its
    /// profile for one that somebody works on, and refuse it or leave it out of a run of all.
    pub(super) async fn end_run_of_another(&self, held: Option<Uuid>) -> Result<()> {
        match self.journal.last_run()? {
            Some(last) if Some(last.job_id) != held => {
                self.hand_back_last_run().await?;
                Ok(())
            }
            _ => Ok(()),
        }
    }
    /// An error says that the server did not answer, so the run may still have its place.
    async fn hand_back_last_run(&self) -> Result<bool> {
        let Some(LastRun { job_id, lease }) = self.journal.last_run()? else {
            return Ok(false);
        };
        let mut body = lease;
        body["reason"] = json!("app_was_cut_off");
        // Without a record: a second time changes nothing, and the claim asks the server anyway.
        let path = format!("/api/v1/jobs/{job_id}/release");
        let answer = self
            .api
            .request(
                Method::POST,
                &path,
                Some(&body),
                Some(Uuid::new_v4()),
                false,
            )
            .await;
        match answer {
            Ok(value) => {
                self.journal.forget_last_run()?;
                Ok(accept_status(value, &["queued", "cancelled", "released"]).is_ok())
            }
            Err(error) if error.definite() => {
                self.journal.forget_last_run()?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}
