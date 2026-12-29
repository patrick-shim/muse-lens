-- Job $1 stored a photo of post $2, the NAS lost it, and the job began to take it again. Before a
-- byte came the photo is on the NAS once more, or the owner's edited copy of it. That one counts:
-- the receipt is again that of the photo there. Another file in its place would be a second copy.
WITH back AS MATERIALIZED (
    SELECT r.id,p.byte_size,p.sha256,p.sha512,p.blake3,again.version
    FROM library.receipts r
    JOIN library.post_photos a ON a.id=r.asset_id AND a.status='saved'
    JOIN library.photos p ON p.id=a.file_id
    JOIN library.photo_presence here ON here.file_id=p.id AND here.shown_file_id IS NOT NULL
    CROSS JOIN LATERAL (
        SELECT (e.detail->'detail'->>'previous_file_version_id')::bigint AS version FROM library.events e
        WHERE e.event_type='audit' AND e.detail->>'action'='asset.lost_photo_taken_again'
          AND e.detail->>'target_id'=$1::uuid::text AND e.detail->'detail'->>'receipt_id'=r.id::text
        ORDER BY e.id DESC LIMIT 1) again
    JOIN library.events v ON v.event_type='file_version' AND v.source_key=jsonb_build_array(again.version)::text
        AND v.file_id=p.id
    WHERE r.kind='asset' AND r.job_id=$1 AND a.post_id=$2 AND r.state IN ('awaiting_analysis','awaiting_upload')
      AND (r.upload_id IS NULL OR EXISTS(SELECT FROM library.processing_tasks t WHERE t.kind='upload' AND t.id=r.upload_id
          AND t.state='declared' AND t.started_at IS NULL AND t.details->>'content_request_id' IS NULL))
      AND NOT EXISTS(SELECT FROM library.processing_tasks t WHERE t.kind='verify' AND t.receipt_id=r.id
          AND (t.state<>'succeeded' OR t.pending_archive_proof IS NOT NULL))
)
UPDATE library.receipts r SET state='retained',verified_file_version_id=back.version,verification_origin='archive_file',
    byte_size=back.byte_size,sha256=back.sha256,sha512=back.sha512,blake3=back.blake3,
    report_id=r.id,analysis=jsonb_build_object('came_back_at',clock_timestamp()),
    error_type=NULL,error_message=NULL,terminal_at=clock_timestamp(),updated_at=clock_timestamp()
FROM back WHERE r.id=back.id
RETURNING r.id,r.asset_id,r.upload_id
