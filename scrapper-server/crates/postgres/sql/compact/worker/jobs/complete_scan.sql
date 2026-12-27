UPDATE library.processing_tasks AS t SET state='complete',
    details=t.details||jsonb_build_object('completed_at',($1)::text,'frontier_committed',(1)::integer,'reached_end',(CASE WHEN $2 THEN 1 ELSE (t.details->>'reached_end')::integer END)::integer) WHERE (t.scan_id=$3) AND (t.kind='scan')
