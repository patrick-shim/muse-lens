UPDATE library.processing_tasks AS t SET state='quarantined',
    finished_at=clock_timestamp(),
    error_type=$1,
    error_message=$2 WHERE (t.id=$3) AND (t.kind='upload')
