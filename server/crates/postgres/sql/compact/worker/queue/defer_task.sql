UPDATE library.processing_tasks AS t SET state=$1,
    not_before=clock_timestamp()+interval '30 seconds',
    finished_at=CASE WHEN $2='failed' THEN clock_timestamp() ELSE NULL END,
    pending_archive_proof=CASE WHEN $2='failed' THEN NULL ELSE t.pending_archive_proof END,
    worker_id=NULL,
    lease_token_sha256=NULL,
    lease_expires_at=NULL,
    error_type=$3,
    error_message=$4 WHERE (t.id=$5) AND (t.kind='publish')
