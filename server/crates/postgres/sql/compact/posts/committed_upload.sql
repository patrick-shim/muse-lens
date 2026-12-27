EXISTS (
    SELECT 1 FROM (SELECT t.*,client_id AS agent_id,(details->>'content_request_id')::uuid AS content_request_id,details->>'content_request_sha256' AS content_request_sha256,details->>'client_sha256' AS client_sha256,(details->>'staged_at')::timestamptz AS staged_at,(details->>'byte_size')::bigint AS byte_size,details->>'sha256' AS sha256,details->>'sha512' AS sha512,details->>'blake3' AS blake3 FROM library.processing_tasks t WHERE kind='upload') committed
    JOIN library.jobs bound_job ON bound_job.id=committed.job_id AND bound_job.profile_id=committed.profile_id
    JOIN (SELECT a.*,a.file_id AS catalog_media_object_id,a.location_id AS catalog_file_instance_id FROM library.post_photos a) bound_asset ON bound_asset.id=committed.asset_id AND bound_asset.post_id=committed.post_id
    JOIN (SELECT p.*,p.carousel_complete::integer AS source_carousel_flag FROM library.posts p) bound_post ON bound_post.id=committed.post_id AND bound_post.profile_id=committed.profile_id
    JOIN (SELECT job_id,asset_id,(detail->>'upload_id')::uuid AS upload_id FROM library.events WHERE event_type='attached_upload') binding
      ON binding.upload_id=committed.id AND binding.job_id=receipts.job_id
     AND binding.asset_id=receipts.asset_id
    JOIN (SELECT report_id AS id,id AS receipt_id,(analysis->>'agent_id')::uuid AS agent_id FROM library.receipts WHERE kind='asset' AND analysis IS NOT NULL) report
      ON report.id=receipts.report_id AND report.receipt_id=receipts.id
     AND report.agent_id=receipts.agent_id
    WHERE committed.id=receipts.upload_id AND committed.job_id=receipts.job_id
      AND committed.asset_id=receipts.asset_id AND committed.agent_id=receipts.agent_id
      AND committed.state IN ('staged','processing','publishing','retained')
      AND committed.content_request_id IS NOT NULL
      AND committed.content_request_sha256 IS NOT NULL
      AND committed.client_sha256=receipts.sha256 AND committed.staged_at IS NOT NULL
      AND committed.byte_size=receipts.byte_size AND committed.sha256=receipts.sha256
      AND committed.sha512=receipts.sha512 AND committed.blake3=receipts.blake3
)