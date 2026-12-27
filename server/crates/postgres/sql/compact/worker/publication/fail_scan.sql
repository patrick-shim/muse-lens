UPDATE library.processing_tasks AS t SET state='error',
    error_type='PublicationIntegrityError',
    error_message='A committed archive publication failed live verification.',
    details=t.details||jsonb_build_object('completed_at',($1)::text) WHERE (t.scan_id IN (
                        SELECT sessions.scan_id
                          FROM (SELECT t.id AS job_id,t.current_run_id AS run_id,t.scan_id AS scan_id,t.last_batch_sequence AS last_batch_sequence,t.discovery_closed AS discovery_closed,t.reached_end AS reached_end,t.browser_sealed_at AS browser_sealed_at,t.browser_started_at AS created_at,t.browser_updated_at AS updated_at,t.coverage_incomplete AS coverage_incomplete FROM library.jobs t WHERE t.current_run_id IS NOT NULL) AS sessions
                          JOIN (SELECT t.job_id AS job_id,t.asset_id AS asset_id,(current_fact.body->>'upload_id')::uuid AS upload_id,t.occurred_at AS created_at FROM library.events t CROSS JOIN LATERAL (SELECT library.fact_detail('attached_upload',t.source_key) AS body) current_fact WHERE t.event_type='attached_upload') AS bindings
                            ON bindings.job_id=sessions.job_id
                         WHERE bindings.upload_id=$2
                    )) AND (t.kind='scan')
