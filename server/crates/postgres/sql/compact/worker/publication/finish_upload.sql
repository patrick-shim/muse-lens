UPDATE library.processing_tasks AS t SET state=$1,
    finished_at=clock_timestamp(),
    error_type=NULL,
    error_message=NULL WHERE (t.id=$2) AND (t.kind='upload')
