//! The calls that bring the bytes of a photo.
use super::*;

pub(super) async fn receipt_status(
    State(s): State<ApiState>,
    Path((id, receipt)): Path<(Uuid, Uuid)>,
    request: Request,
) -> HttpResult<Response> {
    let a = agent(&s, request.headers(), None, AuthenticationMode::ReadOnly).await?;
    Ok(exchange::receipt(
        s.receipts.status(a.id, id, receipt).await?,
    ))
}
pub(super) async fn upload_init(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let k = key(request.headers())?;
    let a = agent(&s, request.headers(), None, AuthenticationMode::RecordUse).await?;
    let p: UploadInitRequest = body(request, s.max_json_bytes).await?;
    response(
        s.uploads
            .initialize_upload(id, a.id, k, &p, s.max_upload_bytes)
            .await?,
    )
}
/// Cancellation closes the channel; the sole blocking owner drops its writer and partial file.
/// Only an explicit EOF message allows the owner to fsync and publish a complete staged object.
pub(super) async fn receive(
    staging: Arc<StagingStore>,
    object_key: String,
    size: u64,
    sha: String,
    body: Body,
) -> HttpResult<ByteIdentity> {
    enum Chunk {
        Data(Bytes),
        End,
    }
    let (tx, mut rx) = mpsc::channel::<Chunk>(2);
    let work = tokio::task::spawn_blocking(move || -> muselens_core::Result<ByteIdentity> {
        match staging.begin(&object_key, size, &sha)? {
            UploadPreparation::Existing(identity) => Ok(identity),
            UploadPreparation::Writer(mut writer) => loop {
                match rx.blocking_recv() {
                    Some(Chunk::Data(bytes)) => writer.write_chunk(&bytes)?,
                    Some(Chunk::End) => return writer.finish(),
                    None => return Err(Error::invalid("Upload stream was interrupted.")),
                }
            },
        }
    });
    let mut stream = body.into_data_stream();
    let mut count = 0_u64;
    while let Some(next) = stream.next().await {
        let chunk = next.map_err(|_| invalid("body"))?;
        count = count
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| invalid("body"))?;
        if count > size {
            return Err(invalid("body"));
        }
        if tx.send(Chunk::Data(chunk)).await.is_err() {
            break;
        }
    }
    if count != size && !tx.is_closed() {
        return Err(invalid("body"));
    }
    let _ = tx.send(Chunk::End).await;
    drop(tx);
    work.await
        .map_err(|_| Error::internal("Staging task could not complete."))?
        .map_err(HttpError::from)
}
pub(super) async fn upload_content(
    State(s): State<ApiState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers();
    let a = agent(&s, h, None, AuthenticationMode::RecordUse).await?;
    let p = UploadContentRequest {
        upload_id: id,
        job_id: parsed_header(h, "x-job-id")?,
        run_id: parsed_header(h, "x-run-id")?,
        agent_id: a.id,
        lease_token: header(h, "x-lease-token")?.to_owned(),
        fence_generation: parsed_header(h, "x-fence-generation")?,
        request_id: key(h)?,
        content_length: parsed_header(h, "content-length")?,
        content_type: header(h, "content-type")?.to_owned(),
        client_sha256: header(h, "x-content-sha256")?.to_owned(),
    };
    if p.fence_generation < 1
        || p.content_length < 1
        || p.content_length > s.max_upload_bytes
        || p.client_sha256.len() != 64
        || !p
            .client_sha256
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err(invalid("header.upload"));
    }
    match s.uploads.reserve_content(&p).await? {
        UploadReservation::Replayed(reply) => replayed::<UploadContentResponse>(reply),
        UploadReservation::Pending {
            staging_object_key,
            declared_byte_size,
            ..
        } => {
            let size = u64::try_from(declared_byte_size).map_err(|_| invalid("upload.size"))?;
            let identity = receive(
                s.staging,
                staging_object_key,
                size,
                p.client_sha256.clone(),
                request.into_body(),
            )
            .await?;
            response(s.uploads.commit_staged(&p, &identity).await?)
        }
    }
}
