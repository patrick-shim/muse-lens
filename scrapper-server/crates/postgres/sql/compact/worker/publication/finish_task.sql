UPDATE library.processing_tasks AS t SET state=$1,
    finished_at=clock_timestamp(),
    last_heartbeat_at=clock_timestamp(),
    pending_archive_proof=NULL,
    error_type=NULL,
    error_message=NULL WHERE (t.id=$2) AND (t.kind='publish')
