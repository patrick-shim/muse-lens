UPDATE library.processing_tasks AS t SET state='error',
    error_type=$2,
    error_message=$3,
    details=t.details||jsonb_build_object('completed_at',($1)::text) WHERE (t.scan_id IN (
                 SELECT scan_id FROM (SELECT t.id AS job_id,t.current_run_id AS run_id,t.scan_id AS scan_id,t.last_batch_sequence AS last_batch_sequence,t.discovery_closed AS discovery_closed,t.reached_end AS reached_end,t.browser_sealed_at AS browser_sealed_at,t.browser_started_at AS created_at,t.browser_updated_at AS updated_at,t.coverage_incomplete AS coverage_incomplete FROM library.jobs t WHERE t.current_run_id IS NOT NULL) AS browser_ingest_sessions WHERE job_id=$4)) AND (t.kind='scan')
