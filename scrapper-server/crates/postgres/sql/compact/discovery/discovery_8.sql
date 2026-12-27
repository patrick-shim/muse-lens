UPDATE library.processing_tasks
SET state='interrupted',finished_at=clock_timestamp(),
    details=details||jsonb_build_object('completed_at',$1::text),
    error_type='BrowserRunSuperseded',
    error_message='A newer fenced browser run restarted this scan.'
WHERE kind='scan' AND scan_id=$2 AND state='running'
