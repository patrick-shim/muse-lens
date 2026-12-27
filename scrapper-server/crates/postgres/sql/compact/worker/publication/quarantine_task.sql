UPDATE library.processing_tasks AS t SET state='quarantined',
    finished_at=clock_timestamp(),
    last_heartbeat_at=clock_timestamp(),
    worker_id=NULL,
    lease_token_sha256=NULL,
    lease_expires_at=NULL,
    pending_archive_proof=NULL,
    error_type=$1,
    error_message=$2 WHERE (t.id=$3) AND (t.kind='publish')
