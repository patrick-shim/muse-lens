UPDATE library.jobs SET state='failed',
    finished_at=clock_timestamp(),
    last_error_type='PublicationIntegrityError',
    last_error_message='A committed archive publication failed live verification.'
 WHERE state NOT IN ('failed','cancelled') AND id IN (
  SELECT binding.job_id FROM library.processing_tasks upload
    JOIN library.events binding ON binding.event_type='attached_upload' AND binding.asset_id=upload.asset_id
     AND (binding.detail->>'upload_id')::uuid=upload.id
   WHERE upload.id=$1 AND upload.kind='upload')
