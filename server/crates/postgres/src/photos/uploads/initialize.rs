//! An app says what it is about to bring; the server answers whether and where it wants the bytes.
use super::*;
use crate::{database_error, photos::asset_declaration::DeclaredAsset};
use muselens_core::base::refusals::Refusal;

/// Who asks, and for which photo or video.
struct Declaration<'a> {
    job_id: Uuid,
    agent_id: Uuid,
    request: &'a UploadInitRequest,
    asset: DeclaredAsset,
    digest: String,
}

/// The upload that will hold the bytes.
struct Declared {
    id: Uuid,
    /// The bytes are here already.
    durable: bool,
    /// Not a byte came yet and nobody reserved the place.
    untouched: bool,
}

pub(super) async fn initialize(
    pool: &PgPool,
    job_id: Uuid,
    agent_id: Uuid,
    request_id: Uuid,
    request: &UploadInitRequest,
    maximum_bytes: i64,
) -> Result<MutationReply<UploadInitResponse>> {
    request.validate()?;
    let digest = request_digest(job_id, request)?;
    let mutation = MutationIdentity {
        agent_id,
        request_id,
        operation: "upload.initialize",
        request_sha256: &digest,
    };
    let descriptor = descriptor(request)?;
    let descriptor_digest = canonical::sha256(&descriptor)?;
    let mut transaction = match idempotency::begin(pool, &mutation, ReplayDecoration::Exact).await?
    {
        Mutation::Fresh(transaction) => transaction,
        Mutation::Replayed(replay) => return Ok(MutationReply::Replayed(replay)),
    };
    leases::lock_writable(
        &mut transaction,
        LeaseIdentity {
            job_id,
            agent_id,
            run_id: request.run_id,
            lease_token: &request.lease_token,
            fence_generation: request.fence_generation,
        },
        &[],
    )
    .await?;
    let asset = declare_asset(
        &mut transaction,
        job_id,
        request.run_id,
        &descriptor,
        maximum_bytes,
    )
    .await?;
    let declaration = Declaration {
        job_id,
        agent_id,
        request,
        asset,
        digest: descriptor_digest,
    };
    let response = match descriptor.kind {
        AssetKind::Video => declaration.video(&mut transaction).await?,
        AssetKind::Photo => declaration.photo(&mut transaction).await?,
    };
    idempotency::accept(transaction, &mutation, response).await
}

fn request_digest(job_id: Uuid, request: &UploadInitRequest) -> Result<Vec<u8>> {
    let mut document = serde_json::to_value(request)
        .map_err(|_| Error::invalid("The upload declaration cannot be encoded."))?;
    let object = document
        .as_object_mut()
        .ok_or_else(|| Error::invalid("The upload declaration must be an object."))?;
    object.remove("receipt_id");
    object.remove("report_id");
    object.insert("job_id".into(), json!(job_id));
    if let (Some(receipt), Some(report)) = (request.receipt_id, request.report_id) {
        object.insert("receipt_id".into(), json!(receipt));
        object.insert("report_id".into(), json!(report));
    }
    canonical::request_digest("upload.initialize", &document)
}

fn descriptor(request: &UploadInitRequest) -> Result<AssetDescriptor> {
    let mut value = serde_json::to_value(request)
        .map_err(|_| Error::invalid("Upload declaration cannot be encoded."))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| Error::invalid("Upload declaration must be an object."))?;
    for field in [
        "run_id",
        "lease_token",
        "fence_generation",
        "receipt_id",
        "report_id",
    ] {
        object.remove(field);
    }
    serde_json::from_value::<AssetDescriptor>(value)
        .map_err(|_| Error::invalid("Upload descriptor violates its canonical contract."))?
        .normalized()
}

impl Declaration<'_> {
    async fn video(
        self,
        transaction: &mut Transaction<'_, Postgres>,
    ) -> Result<UploadInitResponse> {
        let changed = sqlx::query(include_str!("../../../sql/compact/uploads/uploads_06.sql"))
            .bind(self.request.observed_at.utc().to_rfc3339())
            .bind(self.asset.asset_id)
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::refused(
                Refusal::ChangedMeanwhile,
                "Upload state changed before its update.",
            ));
        }
        Ok(self.answer(UploadInitResponseDisposition::VideoSkipped, None))
    }

    async fn photo(
        self,
        transaction: &mut Transaction<'_, Postgres>,
    ) -> Result<UploadInitResponse> {
        let receipt = self.receipt(transaction).await?;
        if ["retained", "filtered"].contains(&receipt.get::<&str, _>("state")) {
            return Ok(self.answer(UploadInitResponseDisposition::AlreadyTerminal, None));
        }
        let upload = self.upload(transaction, &receipt).await?;
        self.bind_receipt(transaction, &receipt, &upload).await?;
        let disposition = if upload.durable {
            UploadInitResponseDisposition::AlreadyStaged
        } else {
            UploadInitResponseDisposition::UploadRequired
        };
        Ok(self.answer(disposition, Some(upload.id)))
    }

    fn answer(
        self,
        disposition: UploadInitResponseDisposition,
        upload_id: Option<Uuid>,
    ) -> UploadInitResponse {
        let wanted = disposition == UploadInitResponseDisposition::UploadRequired;
        UploadInitResponse {
            asset_id: self.asset.asset_id,
            upload_id,
            disposition,
            upload_url: upload_id
                .filter(|_| wanted)
                .map(|id| format!("/api/v1/uploads/{id}/content")),
            descriptor_sha256: self.digest,
            max_bytes: self.asset.effective_maximum,
        }
    }

    /// The accepted receipt that lets the app bring this photo, with these very bytes.
    async fn receipt(&self, transaction: &mut Transaction<'_, Postgres>) -> Result<PgRow> {
        let request = self.request;
        let receipt = sqlx::query(include_str!("../../../sql/compact/uploads/uploads_05.sql"))
            .bind(request.receipt_id)
            .bind(request.report_id)
            .bind(self.job_id)
            .bind(self.asset.asset_id)
            .bind(self.agent_id)
            .fetch_optional(&mut **transaction)
            .await
            .map_err(database_error)?
            .ok_or_else(|| {
                Error::refused(
                    Refusal::UploadClosed,
                    "Photo upload requires an accepted receipt and report.",
                )
            })?;
        let state: &str = receipt.get("state");
        if !["awaiting_upload", "publishing", "retained", "filtered"].contains(&state)
            || (state == "awaiting_upload"
                && receipt.get::<Uuid, _>("last_run_id") != request.run_id)
            || Some(receipt.get::<i64, _>("byte_size")) != request.declared_byte_size
            || receipt.get::<Value, _>("descriptor")["declared_content_type"].as_str()
                != request.declared_content_type.as_deref()
        {
            return Err(Error::refused(
                Refusal::UploadClosed,
                "Receipt state or immutable byte declaration does not authorize this upload.",
            ));
        }
        Ok(receipt)
    }

    /// The upload of this photo: the one there is, taken over if it was cut off, or a new one.
    /// A receipt without an upload never had one, or the NAS lost what the one before brought.
    async fn upload(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        receipt: &PgRow,
    ) -> Result<Declared> {
        let old = if receipt.get::<Option<Uuid>, _>("upload_id").is_some() {
            sqlx::query(include_str!("../../../sql/compact/uploads/uploads_07.sql"))
                .bind(self.job_id)
                .bind(self.asset.asset_id)
                .fetch_optional(&mut **transaction)
                .await
                .map_err(database_error)?
        } else {
            None
        };
        let (row, new) = match old {
            Some(row) => (row, false),
            None => (self.insert(transaction).await?, true),
        };
        let id: Uuid = row.get("id");
        self.bind_asset(transaction, id).await?;
        if new {
            self.record_new(transaction, id).await?;
        }
        let row = self.taken_over(transaction, id, row).await?;
        let state: &str = row.get("state");
        if state == "quarantined" {
            return Err(Error::refused(
                Refusal::PhotoSetAside,
                "A quarantined upload requires explicit recovery.",
            ));
        }
        Ok(Declared {
            id,
            durable: DURABLE.contains(&state),
            untouched: state == "declared"
                && row.get::<Option<Uuid>, _>("content_request_id").is_none(),
        })
    }

    async fn insert(&self, transaction: &mut Transaction<'_, Postgres>) -> Result<PgRow> {
        let id = Uuid::new_v4();
        let key = format!("{}/{}.ready", &id.simple().to_string()[..2], id);
        sqlx::query(include_str!("../../../sql/compact/uploads/uploads_08.sql"))
            .bind(id)
            .bind(self.job_id)
            .bind(self.request.run_id)
            .bind(self.agent_id)
            .bind(self.asset.profile_id)
            .bind(self.asset.post_id)
            .bind(self.asset.asset_id)
            .bind(self.request.declared_byte_size)
            .bind(&self.request.declared_content_type)
            .bind(&self.digest)
            .bind(key)
            .fetch_one(&mut **transaction)
            .await
            .map_err(database_error)
    }

    async fn bind_asset(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        upload_id: Uuid,
    ) -> Result<()> {
        sqlx::query(include_str!("../../../sql/compact/uploads/uploads_09.sql"))
            .bind(self.job_id)
            .bind(self.asset.asset_id)
            .bind(upload_id)
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?;
        let bound: Uuid =
            sqlx::query_scalar(include_str!("../../../sql/compact/uploads/uploads_10.sql"))
                .bind(self.job_id)
                .bind(self.asset.asset_id)
                .fetch_one(&mut **transaction)
                .await
                .map_err(database_error)?;
        if bound != upload_id {
            return Err(Error::refused(
                Refusal::UploadClosed,
                "Asset is already bound to different durable work.",
            ));
        }
        Ok(())
    }

    async fn record_new(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        upload_id: Uuid,
    ) -> Result<()> {
        record(
            transaction,
            AuditEvent {
                actor_type: "agent",
                actor_id: &self.agent_id.to_string(),
                action: "asset.unsubmitted_upload_initialized",
                target_type: "job",
                target_id: Some(&self.job_id.to_string()),
                detail: json!({
                    "run_id": self.request.run_id,
                    "fence_generation": self.request.fence_generation,
                    "receipt_id": self.request.receipt_id,
                    "upload_id": upload_id,
                    "post_id": self.asset.post_id,
                    "disposition": "resume",
                }),
            },
        )
        .await
    }

    /// An upload that another run declared, or that failed, goes on in this run if it never got a
    /// byte. Everything else stays as it is, or is refused.
    async fn taken_over(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        upload_id: Uuid,
        row: PgRow,
    ) -> Result<PgRow> {
        let request = self.request;
        let same_descriptor = verify_constant_time(
            row.get::<&str, _>("descriptor_sha256").as_bytes(),
            self.digest.as_bytes(),
        );
        let old_run: Uuid = row.get("run_id");
        let state: &str = row.get("state");
        let failed = ["error", "abandoned"].contains(&state);
        let unfinished = failed || ["declared", "uploading"].contains(&state);
        if !same_descriptor && old_run == request.run_id {
            return Err(Error::refused(
                Refusal::PhotoBytesDiffer,
                "Upload descriptor conflicts within this fenced run.",
            ));
        }
        if !same_descriptor && !unfinished && !DURABLE.contains(&state) {
            return Err(Error::refused(
                Refusal::PhotoSetAside,
                "Upload is quarantined and requires explicit recovery.",
            ));
        }
        if !unfinished || (same_descriptor && old_run == request.run_id && !failed) {
            return Ok(row);
        }
        if !never_reserved(
            transaction,
            self.job_id,
            self.agent_id,
            request.run_id,
            request.fence_generation,
            upload_id,
        )
        .await?
        {
            return Err(Error::refused(
                Refusal::PhotoSettling,
                "An existing content reservation must settle before upload adoption.",
            ));
        }
        Adoption {
            job_id: self.job_id,
            agent_id: self.agent_id,
            run_id: request.run_id,
            fence_generation: request.fence_generation,
            previous_run_id: old_run,
            receipt_id: request.receipt_id,
            post_id: self.asset.post_id,
            byte_size: request.declared_byte_size,
            content_type: request.declared_content_type.as_deref(),
            descriptor_sha256: &self.digest,
        }
        .of(transaction, upload_id)
        .await
    }

    async fn bind_receipt(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        receipt: &PgRow,
        upload: &Declared,
    ) -> Result<()> {
        if receipt
            .get::<Option<Uuid>, _>("upload_id")
            .is_some_and(|old| old != upload.id)
        {
            return Err(Error::refused(
                Refusal::UploadClosed,
                "Receipt is already bound to another upload.",
            ));
        }
        let changed = sqlx::query(include_str!("../../../sql/compact/uploads/uploads_12.sql"))
            .bind(upload.id)
            .bind(if upload.untouched {
                "awaiting_upload"
            } else {
                "publishing"
            })
            .bind(self.request.run_id)
            .bind(receipt.get::<Uuid, _>("id"))
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?
            .rows_affected();
        if changed != 1 {
            return Err(Error::refused(
                Refusal::ChangedMeanwhile,
                "Upload state changed before its update.",
            ));
        }
        Ok(())
    }
}

/// The bytes came and are safe, on the way to the NAS or on it.
const DURABLE: [&str; 4] = ["staged", "processing", "publishing", "retained"];
