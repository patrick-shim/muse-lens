-- By its photo, which the index asset_evidence finds. By its number alone all uploads there
-- ever were are read.
SELECT binding.job_id FROM library.processing_tasks upload
  JOIN library.events binding ON binding.event_type='attached_upload' AND binding.asset_id=upload.asset_id
   AND (binding.detail->>'upload_id')::uuid=upload.id
 WHERE upload.id=$1 AND upload.kind='upload' ORDER BY binding.job_id
