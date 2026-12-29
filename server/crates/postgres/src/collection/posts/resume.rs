//! What a run still has to do for a post: go on, bring some slides again, or leave it.
use super::*;
use crate::photos::carousel_kind_correction::CorrectedFirstVideo;
use muselens_core::base::refusals::Refusal;
use sqlx::postgres::PgRow;

/// How many slides the post has, by the source and by this job. Each may not know yet.
struct Closure {
    source: Option<i32>,
    job: Option<i32>,
}
impl Closure {
    fn of(state: &PgRow) -> Result<Self> {
        let source_complete: i32 = state.get("source_carousel_complete");
        let source_expected: Option<i32> = state.get("source_expected_assets");
        let job_complete: bool = state.get("carousel_complete");
        let job_expected: Option<i32> = state.get("expected_assets");
        if !matches!(source_complete, 0 | 1)
            || (source_complete == 1) != source_expected.is_some()
            || job_complete != job_expected.is_some()
            || [source_expected, job_expected]
                .into_iter()
                .flatten()
                .any(|count| !(1..=MAX_CAROUSEL_ASSETS as i32).contains(&count))
        {
            return Err(Error::broken("Stored carousel closure is invalid."));
        }
        if source_expected.is_some() && job_expected.is_some() && source_expected != job_expected {
            return Err(Error::broken("Stored carousel closure counts disagree."));
        }
        Ok(Self {
            source: source_expected,
            job: job_expected,
        })
    }
}

pub(super) async fn resume(
    pool: &PgPool,
    job_id: Uuid,
    agent_id: Uuid,
    request_id: Uuid,
    shortcode: &str,
    request: &PostResumeRequest,
) -> Result<MutationReply<PostResumeResponse>> {
    request.validate()?;
    let digest = post_digest("post.resume", job_id, shortcode, request)?;
    let mutation = MutationIdentity {
        agent_id,
        request_id,
        operation: "post.resume",
        request_sha256: &digest,
    };
    let mut transaction =
        match idempotency::begin(pool, &mutation, ReplayDecoration::Duplicate).await? {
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
    let state = sqlx::query(include_str!("../../../sql/compact/posts/posts_7.sql"))
        .bind(job_id)
        .bind(shortcode)
        .bind(request.run_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(crate::database_error)?
        .ok_or_else(|| {
            Error::refused(
                Refusal::PostUnlisted,
                "Post was not accepted by this scan generation.",
            )
        })?;
    let post_skips = request.post_skips == Some(true);
    if post_skips && !post_skip_enabled(&mut transaction, job_id, request.run_id).await? {
        return Err(Error::refused(
            Refusal::SkipsNotAgreed,
            "This run did not negotiate acquisition skips.",
        ));
    }
    let response = if state.get::<String, _>("job_state") == "acquisition_skipped" {
        skipped(&mut transaction, &state, job_id, shortcode, request).await?
    } else if is_over_the_limit(&mut transaction, &state, (job_id, request.run_id)).await? {
        leave_for_the_next_job(&mut transaction, &state, job_id, shortcode).await?
    } else {
        found(
            &mut transaction,
            &state,
            job_id,
            agent_id,
            shortcode,
            request,
        )
        .await?
    };
    idempotency::accept(transaction, &mutation, response).await
}

/// This job skipped the post. An app that knows of skips hears why.
async fn skipped(
    transaction: &mut Transaction<'_, Postgres>,
    state: &PgRow,
    job_id: Uuid,
    shortcode: &str,
    request: &PostResumeRequest,
) -> Result<PostResumeResponse> {
    let date_action: Option<String> = state.get("date_action");
    if request.post_skips != Some(true) {
        return Err(Error::refused(
            Refusal::SkipsNotAgreed,
            "This post requires acquisition skip support.",
        ));
    }
    if (state.get::<String, _>("membership_state") == "unresolved"
        || state.get::<String, _>("defer_stage") == "membership")
        && post_skip_contract(transaction, job_id, request.run_id).await? != Some(2)
    {
        return Err(Error::refused(
            Refusal::SkipsNotAgreed,
            "This post requires membership ignore support.",
        ));
    }
    Ok(PostResumeResponse {
        post_id: state.get("post_id"),
        shortcode: shortcode.to_owned(),
        date_action: date_action.as_deref().unwrap_or("process").parse()?,
        terminal_for_job: true,
        carousel_complete: state.get("carousel_complete"),
        expected_assets: state
            .get::<Option<i32>, _>("expected_assets")
            .map(i64::from),
        slides: Vec::new(),
        ownership_skip_eligible: None,
        acquisition_skipped: Some(true),
        skip_stage: Some(state.get::<String, _>("defer_stage").parse()?),
        skip_reason: Some(state.get::<String, _>("defer_reason").parse()?),
        duplicate: false,
    })
}

/// Whether the job took as many new posts as it may, and this is one more that nobody opened yet.
/// The limit is not for posts that are opened for a lost photo.
async fn is_over_the_limit(
    transaction: &mut Transaction<'_, Postgres>,
    state: &PgRow,
    (job_id, run_id): (Uuid, Uuid),
) -> Result<bool> {
    if state.get::<&str, _>("job_state") != "discovered"
        || state.get::<Option<&str>, _>("date_action").is_some()
        || state.get::<&str, _>("discovery_disposition") == "missing_photo"
    {
        return Ok(false);
    }
    let config = sqlx::query_scalar(
        "SELECT resolved_config FROM library.job_runs WHERE id=$1 AND job_id=$2",
    )
    .bind(run_id)
    .bind(job_id)
    .fetch_one(&mut **transaction)
    .await
    .map_err(crate::database_error)?;
    let selected = super::selected(transaction, job_id, state.get("scan_id")).await?;
    Ok(ValidatedConfiguration::new(config)?.is_post_limit_full(selected))
}

/// Its date is not known, as its page stays closed. The next job finds it again.
async fn leave_for_the_next_job(
    transaction: &mut Transaction<'_, Postgres>,
    state: &PgRow,
    job_id: Uuid,
    shortcode: &str,
) -> Result<PostResumeResponse> {
    let post_id: i64 = state.get("post_id");
    let action = PostSelection::DeferredLimit.as_str();
    sqlx::query(include_str!("../../../sql/compact/posts/posts_5.sql"))
        .bind(action)
        .bind(action)
        .bind(None::<DateTime<Utc>>)
        .bind(None::<NaiveDate>)
        .bind(job_id)
        .bind(post_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    Ok(PostResumeResponse {
        post_id,
        shortcode: shortcode.to_owned(),
        date_action: action.parse()?,
        terminal_for_job: true,
        carousel_complete: false,
        expected_assets: None,
        slides: Vec::new(),
        ownership_skip_eligible: None,
        acquisition_skipped: None,
        skip_stage: None,
        skip_reason: None,
        duplicate: false,
    })
}

/// What the job has of the post, after a cut-off upload of it was put right.
async fn found(
    transaction: &mut Transaction<'_, Postgres>,
    state: &PgRow,
    job_id: Uuid,
    agent_id: Uuid,
    shortcode: &str,
    request: &PostResumeRequest,
) -> Result<PostResumeResponse> {
    let post_id: i64 = state.get("post_id");
    let job_state: String = state.get("job_state");
    let date_action: Option<String> = state.get("date_action");
    let closure = Closure::of(state)?;
    let reopened = approved_count(transaction, post_id, closure.source, closure.job).await?;
    let corrected = effective_first_video(transaction, post_id).await?;
    let open = date_action.as_deref() == Some("process")
        && ["actionable", "accepted"].contains(&job_state.as_str());
    if open {
        recover_unsubmitted_post(
            transaction,
            job_id,
            agent_id,
            request.run_id,
            request.fence_generation,
            post_id,
            UnsubmittedDisposition::Resume,
        )
        .await?;
        keep_what_is_back(transaction, job_id, post_id).await?;
    }
    let identities = request.identities == Some(true);
    // What the NAS lost of a post that this job had whole is taken by the next job, which opens
    // only so many of them, after the new posts. One that this job opened for a lost photo
    // is within that number already, so it is opened again.
    let passed =
        job_state == "accepted" && state.get::<&str, _>("discovery_disposition") != "missing_photo";
    let slides = slides(
        transaction,
        (job_id, post_id),
        identities,
        corrected,
        passed,
    )
    .await?;
    let accepted = closure.job.map(i64::from) == Some(slides.len() as i64)
        && slides.iter().enumerate().all(|(index, slide)| {
            slide.slide_index == index as i64 + 1 && slide.state != ResumeSlideState::Redeclare
        });
    if open && accepted {
        sqlx::query(include_str!("../../../sql/compact/posts/posts_10.sql"))
            .bind(job_id)
            .bind(post_id)
            .execute(&mut **transaction)
            .await
            .map_err(crate::database_error)?;
    } else if open && job_state == "accepted" {
        // The job had it whole. Since then an upload of it was cut off, or it was opened for a
        // lost photo and the NAS lost one once more. The app brings that one again.
        sqlx::query(include_str!("../../../sql/compact/posts/posts_8.sql"))
            .bind(job_id)
            .bind(post_id)
            .execute(&mut **transaction)
            .await
            .map_err(crate::database_error)?;
    }
    let action = if job_state == "deferred_error" {
        "deferred_error"
    } else {
        date_action.as_deref().unwrap_or("process")
    };
    let expected = closure.job.or(closure.source).or(reopened).map(i64::from);
    let ownership_skip_eligible = job_state == "discovered"
        && date_action.is_none()
        && slides.is_empty()
        && ownership_skip_enabled(transaction, job_id, request.run_id).await?
        && lock_ownership_skip_candidate(transaction, job_id, request.run_id, shortcode)
            .await?
            .is_some();
    Ok(PostResumeResponse {
        post_id,
        shortcode: shortcode.into(),
        date_action: action.parse()?,
        terminal_for_job: accepted
            || [
                "history_terminal",
                "outside_window",
                "deferred_limit",
                "deferred_error",
            ]
            .contains(&job_state.as_str()),
        carousel_complete: expected.is_some(),
        expected_assets: expected,
        slides,
        ownership_skip_eligible: ownership_skip_eligible.then_some(true),
        acquisition_skipped: None,
        skip_stage: None,
        skip_reason: None,
        duplicate: false,
    })
}

/// The job began to take a photo again that the NAS had lost, and the photo is back.
async fn keep_what_is_back(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    post_id: i64,
) -> Result<()> {
    let back = sqlx::query(include_str!("../../../sql/compact/posts/photo_back.sql"))
        .bind(job_id)
        .bind(post_id)
        .fetch_all(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    for receipt in &back {
        if let Some(upload) = receipt.get::<Option<Uuid>, _>("upload_id")
            && !crate::photos::uploads::close_unused(
                transaction,
                upload,
                job_id,
                receipt.get("asset_id"),
            )
            .await?
        {
            return Err(Error::refused(
                Refusal::ChangedMeanwhile,
                "Upload state changed before its update.",
            ));
        }
    }
    if !back.is_empty() {
        tracing::info!(event="photos_came_back",trace_id=%job_id,post_id,photos=back.len(),"The NAS has these lost photos again; they are not taken once more");
    }
    Ok(())
}

async fn slides(
    transaction: &mut Transaction<'_, Postgres>,
    (job_id, post_id): (Uuid, i64),
    identities: bool,
    mut corrected: Option<CorrectedFirstVideo>,
    passed: bool,
) -> Result<Vec<ResumeSlide>> {
    let resume_sql = concat!(
        "SELECT assets.id::bigint AS asset_id,assets.slide_index::bigint AS slide_index,assets.stable_key,assets.kind,assets.status AS asset_status,assets.catalog_file_instance_id,receipts.state AS receipt_state,",
        include_str!("../../../sql/compact/posts/committed_upload.sql"),
        include_str!("../../../sql/compact/posts/posts_9.sql")
    );
    let rows = sqlx::query(resume_sql)
        .bind(job_id)
        .bind(post_id)
        .fetch_all(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let mut slides = Vec::with_capacity(rows.len());
    for row in &rows {
        if let Some(proof) =
            corrected.take_if(|proof| proof.asset_id == row.get::<i64, _>("asset_id"))
        {
            slides.push(corrected_slide(row, &proof)?);
            continue;
        }
        let kind: String = row.get("kind");
        let resumed = has(row, &kind, passed)?;
        let source_path: Option<String> = row.get("source_path");
        slides.push(ResumeSlide {
            slide_index: row.get("slide_index"),
            stable_key: row.get("stable_key"),
            kind: kind.parse()?,
            state: resumed.parse()?,
            source_path: source_path.filter(|path| identities && !path.is_empty()),
            width: row
                .get::<Option<i64>, _>("taken_width")
                .filter(|_| identities && resumed == "retained"),
        });
    }
    if corrected.is_some() {
        return Err(Error::broken(
            "Corrected video is absent from the canonical slide set.",
        ));
    }
    Ok(slides)
}

/// The first slide was taken for a photo once and is a video.
fn corrected_slide(row: &PgRow, proof: &CorrectedFirstVideo) -> Result<ResumeSlide> {
    if row.get::<Option<String>, _>("receipt_state").is_some()
        || row.get::<i64, _>("slide_index") != 1
        || row.get::<&str, _>("kind") != "photo"
        || row.get::<&str, _>("asset_status") != "saved"
        || proof.stable_key != row.get::<&str, _>("stable_key")
        || row.get::<Option<i64>, _>("catalog_file_instance_id")
            != Some(proof.retained_file_instance_id)
    {
        return Err(Error::broken(
            "Corrected video conflicts with current-job history.",
        ));
    }
    Ok(ResumeSlide {
        slide_index: row.get("slide_index"),
        stable_key: row.get("stable_key"),
        kind: "video".parse()?,
        state: ResumeSlideState::SkippedVideo,
        source_path: None,
        width: None,
    })
}

/// What the server has of a slide. With `passed` a stored photo that the NAS lost is left to the
/// next job.
fn has(row: &PgRow, kind: &str, passed: bool) -> Result<&'static str> {
    let asset: String = row.get("asset_status");
    let needed = row.get::<bool, _>("photo_needed") && !(passed && asset == "saved");
    if !["photo", "video"].contains(&kind) {
        return Err(Error::refused(
            Refusal::SlidesDiffer,
            "Accepted carousel contains an unresolved media kind.",
        ));
    }
    if kind == "video" && asset == "skipped_video" {
        return Ok("skipped_video");
    }
    Ok(
        match row.get::<Option<String>, _>("receipt_state").as_deref() {
            // This job stored it, and the NAS does not have it any more.
            Some("retained") if needed => "redeclare",
            Some("retained") => "retained",
            Some("filtered") => "filtered",
            Some("publishing") if row.get::<bool, _>("upload_committed") => "publishing",
            Some("publishing") => {
                return Err(Error::refused(
                    Refusal::PhotoSettling,
                    "Uncommitted content must settle before this post can be reused.",
                ));
            }
            // Nobody knows yet whether the NAS has it, and mostly it does not. An app that began anew
            // has no bytes of it any more, so it brings them again.
            Some(_) => "redeclare",
            None => match asset.as_str() {
                // Not on the NAS, whatever was recorded, or chosen by the owner.
                "saved" | "filtered" if needed => "redeclare",
                "saved" => "retained",
                "filtered" => "filtered",
                _ => "redeclare",
            },
        },
    )
}
