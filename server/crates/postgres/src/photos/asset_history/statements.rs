pub(super) const FIND_OBJECT: &str = "SELECT id::bigint AS id,sha512 FROM library.photos WHERE byte_size=$1 AND sha256=$2 AND blake3=$3 FOR UPDATE";
pub(super) const COMPLETE_HASH: &str =
    "UPDATE library.photos SET sha512=$1,hash_completeness='complete_triple_hash'WHERE id=$2";
pub(super) const SOURCE: &str = "INSERT INTO library.events(event_type,source_key,detail)
 SELECT 'source',jsonb_build_array(n)::text,jsonb_build_object(
   'id',n,
   'source_system','instagram',
   'source_account',$1::text,
   'external_collection',$1::text,
   'external_item',$2::text,
   'external_asset',$3::text,
   'observed_at',$4::text,
   'acquired_at',$4::text,
   'source_metadata_json',$5::text,
   'created_at',$4::text)
 FROM library.next_history_id('media_catalog.source_records_id_seq') n ON CONFLICT DO NOTHING RETURNING (detail->>'id')::bigint";
pub(super) const FIND_SOURCE: &str = "SELECT (detail->>'id')::bigint FROM library.events WHERE event_type='source' AND detail->>'source_system'='instagram'
 AND detail->>'source_account'=$1 AND detail->>'external_collection'=$1 AND detail->>'external_item'=$2 AND detail->>'external_asset'=$3";
pub(super) const LINK: &str = "INSERT INTO library.events(event_type,source_key,file_id,detail)
 SELECT 'file_source',jsonb_build_array(n)::text,$1::bigint,jsonb_build_object(
   'id',n,
   'source_record_id',$2::bigint,
   'relationship','acquired',
   'observed_at',$3::text,
   'created_at',$3::text)
 FROM library.next_history_id('media_catalog.media_source_links_id_seq') n ON CONFLICT DO NOTHING RETURNING (detail->>'id')::bigint";
pub(super) const FIND_LINK: &str = "SELECT (detail->>'id')::bigint FROM library.events WHERE event_type='file_source' AND file_id=$1
 AND (detail->>'source_record_id')::bigint=$2 AND detail->>'relationship'='acquired'";
pub(super) const REFRESH: &str = "UPDATE library.photo_locations SET observed_byte_size=$1,observed_mtime_ns=$2,verified_at=$3,last_seen_at=$3,absent_at=NULL,asked_at=NULL WHERE id=$4";
pub(super) const ADD_PATH: &str = "WITH arrived AS (UPDATE library.photos p SET added_at=clock_timestamp(),added_via='collected'
  WHERE p.id=$1 AND $5<>'filtered' AND NOT EXISTS(SELECT FROM library.photo_locations l WHERE l.file_id=p.id AND l.state<>'filtered'))
 INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,observed_byte_size,observed_mtime_ns,created_at,verified_at,deleted_at,last_seen_at)VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$8)RETURNING id::bigint";
pub(super) const ANALYSIS: &str = "INSERT INTO library.events(event_type,source_key,file_id,detail)
 SELECT 'analysis',jsonb_build_array(n)::text,$1::bigint,jsonb_build_object(
   'id',n,
   'source_record_id',$2::bigint,
   'media_source_link_id',$3::bigint,
   'analysis_type','retention',
   'result',$4::text,
   'confidence',NULL,
   'action',$5::text,
   'tool_name',$6::text,
   'tool_version',$7::text,
   'model_version',$8::text,
   'policy_version',$9::text,
   'config_fingerprint',$10::text,
   'evidence_json',$11::text,
   'evidence_sha256',$12::text,
   'error_type',$13::text,
   'error_message',$14::text,
   'duration_ms',$15::double precision,
   'started_at',$16::text,
   'finished_at',$17::text,
   'created_at',$17::text)
 FROM library.next_history_id('media_catalog.analysis_events_id_seq') n RETURNING (detail->>'id')::bigint";
pub(super) const PROVENANCE: &str = "INSERT INTO library.events(event_type,source_key,file_id,location_id,detail)
 SELECT 'provenance',jsonb_build_array(n)::text,$1::bigint,$4::bigint,jsonb_build_object(
   'id',n,
   'source_record_id',$2::bigint,
   'media_source_link_id',$3::bigint,
   'event_type','instagram_file_version_observed',
   'attribution_kind','observed_source',
   'issuer','instagram-client',
   'tool_version',$5::text,
   'evidence_sha256',$6::text,
   'evidence_reference',NULL,
   'confidence',NULL,
   'status',$7::text,
   'observed_at',$8::text,
   'created_at',$8::text,
   'supersedes_event_id',NULL)
 FROM library.next_history_id('media_catalog.provenance_events_id_seq') n RETURNING (detail->>'id')::bigint";
pub(super) const LOCK: &str = "SELECT id::bigint FROM library.post_photos WHERE id=$1 FOR UPDATE";
pub(super) const ATTEMPT_COUNT: &str = "SELECT coalesce(max(attempt_number),0)::bigint+1 FROM library.processing_tasks WHERE kind='attempt' AND asset_id=$1";
pub(super) const ATTEMPT: &str =
    "INSERT INTO library.processing_tasks(kind,attempt_id,asset_id,attempt_number,state,details)
 SELECT 'attempt',n,$1::bigint,$2::bigint,$3::text,jsonb_build_object(
   'source_host',$4::text,
   'source_path',$5::text,
   'source_url_sha256',$6::text,
   'response_content_type',$7::text,
   'response_content_length',$8::bigint,
   'duration_ms',NULL,
   'filename',$9::text,
   'sha256',$10::text,
   'sha512',$11::text,
   'blake3',$12::text,
   'hash_completeness','complete_triple_hash',
   'byte_size',$8::bigint,
   'started_at',$13::text,
   'finished_at',$13::text)
 FROM library.next_history_id('instagram_ingest.asset_attempts_id_seq') n RETURNING attempt_id";
pub(super) const PUBLISH: &str =
    "INSERT INTO library.processing_tasks(kind,publication_id,asset_id,attempt_id,state,details)
 SELECT 'publication',n,$1::bigint,$2::bigint,'committed',jsonb_build_object(
   'filename',$3::text,
   'sha256',$4::text,
   'sha512',$5::text,
   'blake3',$6::text,
   'hash_completeness','complete_triple_hash',
   'byte_size',$7::bigint,
   'detection_required',0,
   'started_at',$8::text,
   'completed_at',$8::text)
 FROM library.next_history_id('instagram_ingest.asset_publications_id_seq') n";
/// The slide keeps the photo that the post collected while it is on the NAS. Without it
/// there, only other bytes that are stored take its place, not a refused download. A wider
/// one takes the place of what was collected, not of what the owner brought.
pub(super) const KEEP_COLLECTED: &str = "UPDATE library.post_photos s SET updated_at=$4,completed_at=$4,last_error_type=NULL,last_error_message=NULL,status='saved'
 WHERE s.id=$1 AND (s.file_id<>$2 OR NOT $3)
  AND NOT ($3 AND EXISTS(SELECT FROM library.photos old JOIN library.photos new ON new.id=$2
   WHERE old.id=s.file_id AND new.pixel_width>old.pixel_width AND old.added_via IS DISTINCT FROM 'owner'))
  AND EXISTS(SELECT FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
   WHERE l.file_id=s.file_id AND (l.state IN ('retained','conflicting') AND r.archive_uuid IS NOT NULL OR NOT $3 AND l.state<>'filtered'))";

/// The place of this photo at a path, or the state that a new one gets there. Two records
/// can have one name: spellings that differ, or a file that the owner put in the place of
/// another one. The older record stays until the scanner has decided about it.
pub(super) async fn place_at(
    connection: &mut sqlx::PgConnection,
    context: &super::HistoryContext,
    name: &str,
    photo: i64,
) -> muselens_core::Result<(Option<sqlx::postgres::PgRow>, &'static str)> {
    let own = sqlx::query(
        "SELECT id,file_id AS media_object_id FROM library.photo_locations WHERE storage_location_key=$1
          AND coalesce(relative_directory,'')=$2 AND filename=$3 AND file_id=$4 AND state IN ('retained','conflicting')
          ORDER BY state='conflicting',id LIMIT 1 FOR UPDATE",
    )
    .bind(&context.storage_location_key)
    .bind(&context.folder)
    .bind(name)
    .bind(photo)
    .fetch_optional(&mut *connection)
    .await
    .map_err(crate::database_error)?;
    let held: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM library.photo_locations WHERE storage_location_key=$1 AND state='retained'
          AND library.portable_key(relative_path) COLLATE \"C\"=library.portable_path($2,$3) COLLATE \"C\")",
    )
    .bind(&context.storage_location_key)
    .bind(&context.folder)
    .bind(name)
    .fetch_one(connection)
    .await
    .map_err(crate::database_error)?;
    Ok((own, if held { "conflicting" } else { "retained" }))
}
