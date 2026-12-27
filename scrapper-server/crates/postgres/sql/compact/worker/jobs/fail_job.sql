UPDATE library.jobs AS t SET state='failed',
    finished_at=clock_timestamp(),
    last_error_type='ProcessingIncomplete',
    last_error_message='One or more accepted assets did not complete.' WHERE (t.id=$1) AND (TRUE)
