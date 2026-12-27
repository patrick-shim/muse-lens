SELECT EXISTS (
    SELECT 1 FROM (SELECT * FROM library.receipts WHERE kind='asset') receipts
    JOIN (SELECT a.*,a.file_id AS catalog_media_object_id,a.location_id AS catalog_file_instance_id FROM library.post_photos a) assets ON assets.id=receipts.asset_id
    WHERE receipts.job_id=$1 AND assets.post_id=$2
      AND receipts.state IN ('verifying_existing','publishing')
) OR EXISTS (
    SELECT 1 FROM (SELECT t.*,client_id AS agent_id,(details->>'content_request_id')::uuid AS content_request_id,details->>'content_request_sha256' AS content_request_sha256,details->>'client_sha256' AS client_sha256,(details->>'staged_at')::timestamptz AS staged_at,(details->>'byte_size')::bigint AS byte_size,details->>'sha256' AS sha256,details->>'sha512' AS sha512,details->>'blake3' AS blake3 FROM library.processing_tasks t WHERE kind='upload') uploads
    WHERE uploads.job_id=$1 AND uploads.post_id=$2
      AND uploads.state NOT IN ('retained','error','quarantined','abandoned')
) OR EXISTS (
    SELECT 1 FROM (SELECT * FROM library.processing_tasks WHERE kind='publish') tasks
    JOIN (SELECT t.*,client_id AS agent_id,(details->>'content_request_id')::uuid AS content_request_id,details->>'content_request_sha256' AS content_request_sha256,details->>'client_sha256' AS client_sha256,(details->>'staged_at')::timestamptz AS staged_at,(details->>'byte_size')::bigint AS byte_size,details->>'sha256' AS sha256,details->>'sha512' AS sha512,details->>'blake3' AS blake3 FROM library.processing_tasks t WHERE kind='upload') uploads ON uploads.id=tasks.upload_id
    WHERE tasks.job_id=$1 AND uploads.post_id=$2
      AND (tasks.state NOT IN ('succeeded','failed','quarantined') OR tasks.pending_archive_proof IS NOT NULL)
) OR EXISTS (
    SELECT 1 FROM (SELECT * FROM library.processing_tasks WHERE kind='verify') tasks
    JOIN (SELECT * FROM library.receipts WHERE kind='asset') receipts ON receipts.id=tasks.receipt_id
    JOIN (SELECT a.*,a.file_id AS catalog_media_object_id,a.location_id AS catalog_file_instance_id FROM library.post_photos a) assets ON assets.id=receipts.asset_id
    WHERE receipts.job_id=$1 AND assets.post_id=$2
      AND (tasks.state NOT IN ('succeeded','failed','quarantined') OR tasks.pending_archive_proof IS NOT NULL)
)
