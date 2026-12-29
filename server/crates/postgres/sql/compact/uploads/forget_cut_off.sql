UPDATE library.processing_tasks AS t
SET state='declared',started_at=NULL,error_type=NULL,error_message=NULL,
    details=t.details||jsonb_build_object('content_request_id',NULL,'content_request_sha256',NULL,'client_sha256',NULL)
WHERE t.kind='upload' AND t.job_id=$1 AND t.run_id<>$2 AND t.state IN ('uploading','error')
  AND t.details->>'staged_at' IS NULL
