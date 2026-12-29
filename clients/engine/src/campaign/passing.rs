//! Which profiles a run of all passes over, and how it goes on without them.
use super::*;

/// So many private or missing profiles one after another are no accident: Instagram may show
/// this login nothing any more.
const UNSEEN_IN_A_ROW: u32 = 5;

impl Runner {
    /// Whether a run of all goes on with the next profile after this end. A profile that shows
    /// its posts to nobody ends its own run too, because trying again changes nothing.
    pub(super) fn passes_over(&self, error: &Error) -> bool {
        match error.kind {
            Kind::ProfilePrivate | Kind::ProfileGone => self.passed_in_a_row < UNSEEN_IN_A_ROW,
            // The first time the run stops, so that the owner is asked. The others need not wait
            // for the answer, and nothing is taken from this one.
            Kind::ProfileReplaced => {
                self.already_asked && self.passed_in_a_row < UNSEEN_IN_A_ROW && self.is_of_all()
            }
            // Two in a row, and it is not the profile that cannot be read.
            _ if error.is_list_unread() => self.passed_in_a_row == 0 && self.is_of_all(),
            Kind::PostFailureCeiling
                if !error.is_page_changed() && !error.is_person_check_unavailable() =>
            {
                self.passed_in_a_row == 0 && self.is_of_all()
            }
            // Every other post was taken. The rest is looked at in the next run.
            Kind::IncompleteWork => self.passed_in_a_row < UNSEEN_IN_A_ROW && self.is_of_all(),
            _ => error.is_disagreement() && self.passed_in_a_row == 0 && self.is_of_all(),
        }
    }
    fn is_of_all(&self) -> bool {
        self.journal
            .state()
            .is_ok_and(|state| state.campaign.is_some_and(|c| c.profile_username.is_none()))
    }
    /// Lets the job of this profile go once the server knows that it ended.
    pub(super) async fn pass_over(&mut self, job: &ClaimResponse, error: &Error) -> Result<()> {
        let status = self.status(job.job_id, job.campaign_id).await?;
        if !status.terminal {
            return Err(error.clone());
        }
        let news = match error.kind {
            Kind::ProfilePrivate => News::PrivatePassed,
            Kind::ProfileGone => News::GonePassed,
            Kind::ProfileReplaced => News::WhosePassed,
            _ if error.is_list_unread() => News::ListPassed,
            _ => News::RestPassed,
        };
        self.passed_in_a_row += 1;
        self.journal.clear_job(job.campaign_id, job.job_id)?;
        self.pipe.news(news, None, error.message(), true).await
    }
}
