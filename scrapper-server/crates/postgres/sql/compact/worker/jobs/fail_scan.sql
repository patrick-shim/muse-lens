UPDATE library.processing_tasks AS t SET state='error',
    error_type='ProcessingIncomplete',
    error_message='One or more accepted assets did not complete.',
    details=t.details||jsonb_build_object('completed_at',($1)::text) WHERE (t.scan_id=$2) AND (t.kind='scan')
