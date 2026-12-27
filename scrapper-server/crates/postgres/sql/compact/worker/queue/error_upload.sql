UPDATE library.processing_tasks AS t SET state='error',
    error_type='AttemptsExhausted',
    error_message='Processor retry limit was exhausted.' WHERE (t.id=$1) AND (t.kind='upload')
