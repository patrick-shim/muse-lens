//! Sending the bytes of a photo.
use super::*;

impl ApiClient {
    pub async fn upload(
        &self,
        policy: &Mutation<'_>,
        upload: Uuid,
        job: &muselens_core::contracts::jobs::ClaimResponse,
        payload: Arc<Vec<u8>>,
        mime: &str,
        identity: &muselens_core::photos::media::ByteIdentity,
    ) -> Result<Value> {
        self.upload_inner(policy, upload, job, payload, mime, identity)
            .await
            .map_err(|error| error.at_operation(policy.operation))
    }
    async fn upload_inner(
        &self,
        policy: &Mutation<'_>,
        upload: Uuid,
        job: &muselens_core::contracts::jobs::ClaimResponse,
        payload: Arc<Vec<u8>>,
        mime: &str,
        identity: &muselens_core::photos::media::ByteIdentity,
    ) -> Result<Value> {
        policy.validate()?;
        if policy.response_binding.is_some() {
            return Err(Error::new(Kind::Protocol));
        }
        policy.check().await?;
        identity.validate()?;
        if identity.byte_size != payload.len() as u64
            || &crate::base::hash::hash_bytes(&payload)? != identity
        {
            return Err(Error::new(Kind::Validation));
        }
        let key = policy.journal.bound_key(
            policy.run,
            policy.operation,
            policy.receipt,
            policy.response_binding.as_ref(),
        )?;
        let content = format!("/api/v1/uploads/{upload}/content");
        let mut attempt = 0;
        let mut slept = AfterSleep::new();
        loop {
            policy.check().await?;
            let sent = wake::mark();
            let started = std::time::Instant::now();
            self.trace(
                "begin",
                json!({"mutation_id":key}),
                json!({"operation":"upload.content","attempt":attempt,"byte_size":payload.len()}),
                None,
            );
            // One that cannot begin is tried again like one that got lost.
            let begun = self.way.request(Method::PUT, &content).await;
            let request = match begun {
                Ok(request) => Some(
                    self.signed(request)?
                        .header("Idempotency-Key", key.to_string())
                        .header(REQUEST, key.to_string())
                        .header("X-Job-ID", job.job_id.to_string())
                        .header("X-Run-ID", job.run_id.to_string())
                        .header("X-Lease-Token", &job.lease_token)
                        .header("X-Fence-Generation", job.fence_generation.to_string())
                        .header("X-Content-SHA256", &identity.sha256)
                        .header(header::CONTENT_TYPE, mime)
                        .header(header::CONTENT_LENGTH, payload.len())
                        .header(header::ACCEPT, "application/json")
                        .header(header::ACCEPT_ENCODING, "identity")
                        .body(payload.as_ref().clone()),
                ),
                Err(_) => None,
            };
            let response = match request {
                Some(request) => request.send().await.ok(),
                None => None,
            };
            let status = response.as_ref().map(|response| response.status().as_u16());
            let result = match response {
                Some(response) => {
                    wake::answered(sent, told_at(&response));
                    let status = response.status().as_u16();
                    decode_response(response, false)
                        .await
                        .map_err(|error| error.at_http_response(status))
                }
                None => {
                    self.way.lost().await;
                    Err(Error::new(Kind::Transport).at_stage(ApiStage::Transport))
                }
            }
            .map_err(|error| error.of_request(key));
            let mut facts = json!({"operation":"upload.content","phase":"response","attempt":attempt,"outcome":if result.is_ok(){"pending"}else{"failed"}});
            if let Some(status) = status {
                facts["http_status"] = json!(status);
            }
            self.trace(
                if result.is_ok() { "end" } else { "fail" },
                json!({"mutation_id":key}),
                facts,
                Some(started.elapsed()),
            );
            match result {
                Ok(Some(value)) => {
                    let accepted = muselens_core::contracts::media::UploadContentResponse::decode(
                        value.clone(),
                    )
                    .map_err(|error| {
                        self.unread(error.into(), "upload.content", key)
                            .at_stage(ApiStage::Acknowledgement)
                    })?;
                    if accepted.upload_id != upload
                        || accepted.byte_size != payload.len() as i64
                        || accepted.sha256 != identity.sha256
                        || accepted.sha512 != identity.sha512
                        || accepted.blake3 != identity.blake3
                    {
                        return Err(Error::new(Kind::Protocol).at_stage(ApiStage::Acknowledgement));
                    }
                    policy
                        .journal
                        .complete(key)
                        .map_err(|error| error.at_stage(ApiStage::Recovery))?;
                    return Ok(value);
                }
                Ok(None) => {
                    return Err(Error::new(Kind::Protocol).at_stage(ApiStage::Acknowledgement));
                }
                Err(error) => {
                    if !error.retryable() {
                        if error.definite() {
                            policy.journal.complete(key)?;
                        }
                        return Err(error);
                    }
                    if let Some(pause) = slept.pause(sent, &error, policy) {
                        policy.wait(pause).await?;
                        continue;
                    }
                    if attempt + 1 == policy.attempts {
                        if error.definite() {
                            policy.journal.complete(key)?;
                        }
                        return Err(error);
                    }
                    policy
                        .wait(wake::retry_after(
                            policy.backoff,
                            policy.max_backoff,
                            attempt,
                        ))
                        .await?;
                    attempt += 1;
                }
            }
        }
    }
}
