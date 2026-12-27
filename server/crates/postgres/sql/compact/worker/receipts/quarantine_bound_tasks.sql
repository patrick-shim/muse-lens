UPDATE library.processing_tasks AS t SET state='quarantined',
    finished_at=clock_timestamp(),
    pending_archive_proof=NULL,
    error_type=$1,
    error_message=$2 WHERE (t.receipt_id=$3) AND (t.kind='verify')
