UPDATE library.processing_tasks AS t SET state='failed',
    finished_at=clock_timestamp(),
    pending_archive_proof=NULL,
    error_type='AttemptsExhausted',
    error_message='Archive verification retry limit was exhausted.' WHERE (t.id=$1) AND (t.kind='verify')
