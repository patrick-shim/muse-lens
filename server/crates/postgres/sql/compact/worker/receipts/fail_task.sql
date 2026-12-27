UPDATE library.processing_tasks AS t SET state=$1,
    not_before=clock_timestamp()+interval '30 seconds',
    worker_id=NULL,
    lease_token_sha256=NULL,
    lease_expires_at=NULL,
    finished_at=CASE WHEN $2 THEN NULL ELSE clock_timestamp() END,
    pending_archive_proof=CASE WHEN $2 THEN t.pending_archive_proof ELSE NULL END,
    error_type=$3,
    error_message=$4 WHERE (t.id=$5) AND (t.kind='verify')
