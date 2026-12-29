UPDATE library.processing_tasks SET state='error',
    error_type='PublicationIntegrityError',
    error_message='A committed archive publication failed live verification.',
    details=details||jsonb_build_object('completed_at',($1)::text)
 WHERE kind='scan' AND scan_id IN (
  SELECT scan_id FROM library.jobs WHERE current_run_id IS NOT NULL AND id IN (
  SELECT binding.job_id FROM library.processing_tasks upload
    JOIN library.events binding ON binding.event_type='attached_upload' AND binding.asset_id=upload.asset_id
     AND (binding.detail->>'upload_id')::uuid=upload.id
   WHERE upload.id=$2 AND upload.kind='upload'))
