//! Audited effective kind for an exact canonical slide with retained photo history.
//! These corrections were recorded once; this code only reads them.
use crate::database_error;
use muselens_core::{
    Error, Result, base::canonical, photos::corrections::CorrectCarouselKindRequest,
};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

pub(crate) const ACTION: &str = "post.carousel.kind.correct";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CorrectionEvidence {
    request: CorrectCarouselKindRequest,
    request_sha256: String,
    previous_status: String,
    archive_uuid: Uuid,
    catalog_location_key: String,
    filesystem_binding_sha256: String,
}

pub(crate) struct CorrectedFirstVideo {
    pub(crate) asset_id: i64,
    pub(crate) stable_key: String,
    pub(crate) retained_file_instance_id: i64,
}

pub(crate) async fn effective_first_video(
    connection: &mut PgConnection,
    post_id: i64,
) -> Result<Option<CorrectedFirstVideo>> {
    let rows = sqlx::query(include_str!(
        "../../sql/compact/corrections/carousel_kind_correction_1.sql"
    ))
    .bind(ACTION)
    .bind(post_id.to_string())
    .fetch_all(&mut *connection)
    .await
    .map_err(database_error)?;
    let row = match rows.as_slice() {
        [] => return Ok(None),
        [row] => row,
        _ => return Err(invalid_evidence()),
    };
    let (_, evidence) = decode_evidence(row)?;
    let request = evidence.request;
    let asset_id = request.first_photo_asset_id;
    let stable_key = request.traversals[0].stable_key.clone();
    let intact: bool = sqlx::query_scalar(include_str!(
        "../../sql/compact/corrections/carousel_kind_correction_2.sql"
    ))
    .bind(post_id)
    .bind(&request.shortcode)
    .bind(request.traversals[0].final_count)
    .bind(asset_id)
    .bind(&stable_key)
    .bind(request.retained_file_instance_id)
    .fetch_one(connection)
    .await
    .map_err(database_error)?;
    if !intact {
        return Err(invalid_evidence());
    }
    Ok(Some(CorrectedFirstVideo {
        asset_id,
        stable_key,
        retained_file_instance_id: request.retained_file_instance_id,
    }))
}

fn decode_evidence(row: &PgRow) -> Result<(i64, CorrectionEvidence)> {
    let evidence: CorrectionEvidence =
        serde_json::from_value(row.get("detail")).map_err(|_| invalid_evidence())?;
    let target = row
        .get::<Option<String>, _>("target_id")
        .ok_or_else(invalid_evidence)?;
    let post_id = target
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0 && id.to_string() == target)
        .ok_or_else(invalid_evidence)?;
    evidence
        .request
        .validate()
        .map_err(|_| invalid_evidence())?;
    if row.get::<String, _>("actor_type") != "system"
        || row.get::<String, _>("target_type") != "post"
        || row.get::<String, _>("actor_id") != evidence.request.actor
        || request_digest(&evidence.request)? != evidence.request_sha256
        || !source_status(&evidence.previous_status)
        || evidence.archive_uuid.is_nil()
        || evidence.catalog_location_key.is_empty()
        || evidence
            .request
            .legacy_archive_location
            .as_ref()
            .is_some_and(|location| location != &evidence.catalog_location_key)
        || !sha256_digest(&evidence.filesystem_binding_sha256)
    {
        return Err(invalid_evidence());
    }
    Ok((post_id, evidence))
}

fn request_digest(request: &CorrectCarouselKindRequest) -> Result<String> {
    Ok(hex::encode(canonical::request_digest(ACTION, request)?))
}

fn source_status(status: &str) -> bool {
    matches!(status, "complete" | "discovered" | "processing" | "error")
}

fn sha256_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn invalid_evidence() -> Error {
    Error::broken("Stored carousel kind correction evidence is invalid.")
}
