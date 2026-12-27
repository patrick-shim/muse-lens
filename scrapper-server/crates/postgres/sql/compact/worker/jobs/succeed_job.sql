UPDATE library.jobs AS t SET state='succeeded',
    finished_at=clock_timestamp(),
    last_error_type=NULL,
    last_error_message=NULL WHERE (t.id=$1) AND (TRUE)
