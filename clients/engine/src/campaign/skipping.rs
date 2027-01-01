//! The posts that are not taken, told to the server and to the owner.
use super::*;

impl Runner {
    pub(super) async fn record_acquisition_skip(
        &self,
        work: &Work<'_>,
        shortcode: &str,
        stage: &str,
        reason: &str,
    ) -> Result<bool> {
        let mut body = lease_body(work.job);
        body["stage"] = json!(stage);
        body["reason"] = json!(reason);
        body["attempts"] = json!(1);
        let request = envelope(work.job.job_id, Some(shortcode), None, &body)?;
        let mut policy = mutation(
            &self.journal,
            work.job,
            work.settings,
            "post.skip",
            &request,
        )
        .guarded(work.lease);
        policy.response_binding = Some(ReceiptBinding::AcquisitionSkip(
            AcquisitionSkipExpectation {
                shortcode: shortcode.to_owned(),
            },
        ));
        let result = self
            .api
            .mutation(
                &policy,
                &format!("/api/v1/jobs/{}/posts/{shortcode}/skip", work.job.job_id),
                &body,
                false,
                |_| Ok(()),
            )
            .await;
        match result {
            Ok(()) => {
                let skip = AcquisitionSkip {
                    shortcode: shortcode.to_owned(),
                    stage: stage.parse().map_err(|_| Error::new(Kind::Protocol))?,
                    reason: reason.parse().map_err(|_| Error::new(Kind::Protocol))?,
                };
                self.pipe
                    .progress(Update::AcquisitionSkipped {
                        skip: &skip,
                        unresolved: stage == "membership",
                    })
                    .await?;
                self.pipe.news(News::PostSkipped,None,&format!("Skipped post {shortcode}: {}. The server decides when it is tried again; saved photos stay preserved.", workflow::skip_message(reason)), false).await?;
                Ok(true)
            }
            Err(error)
                if error.code.as_deref() == Some("acquisition_skip_pending")
                    || error.is_refused_post() =>
            {
                self.pipe.event("A post still has accepted work awaiting server settlement. It remains retryable while the run continues with other posts.",true).await?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
    /// False: the server does not take this word about the post.
    pub(super) async fn record_ownership_skip(
        &self,
        work: &Work<'_>,
        shortcode: &str,
    ) -> Result<bool> {
        let mut body = lease_body(work.job);
        body["stage"] = json!("ownership");
        body["reason"] = json!("ownership_unverified");
        let request = envelope(work.job.job_id, Some(shortcode), None, &body)?;
        let mut policy = mutation(
            &self.journal,
            work.job,
            work.settings,
            "post.defer",
            &request,
        )
        .guarded(work.lease);
        policy.response_binding = Some(ReceiptBinding::OwnershipSkip(OwnershipSkipExpectation {
            shortcode: shortcode.to_owned(),
        }));
        let told = self
            .api
            .mutation(
                &policy,
                &format!("/api/v1/jobs/{}/posts/{shortcode}/defer", work.job.job_id),
                &body,
                false,
                |_| Ok(()),
            )
            .await;
        match told {
            Err(refused) if refused.is_refused_post() || refused.kind == Kind::Conflict => {
                return Ok(false);
            }
            told => told?,
        }
        self.pipe
            .news(
                News::PostOfOthers,
                None,
                "Left out one post of somebody else. It is not opened again.",
                false,
            )
            .await?;
        Ok(true)
    }
}
