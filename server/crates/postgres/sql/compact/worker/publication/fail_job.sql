UPDATE library.jobs AS t SET state='failed',
    finished_at=clock_timestamp(),
    last_error_type='PublicationIntegrityError',
    last_error_message='A committed archive publication failed live verification.' WHERE (t.id IN (
                        SELECT job_id FROM (SELECT t.job_id AS job_id,t.asset_id AS asset_id,(current_fact.body->>'upload_id')::uuid AS upload_id,t.occurred_at AS created_at FROM library.events t CROSS JOIN LATERAL (SELECT library.fact_detail('attached_upload',t.source_key) AS body) current_fact WHERE t.event_type='attached_upload') AS job_asset_bindings
                         WHERE upload_id=$1
                    ) AND t.state NOT IN ('failed','cancelled')) AND (TRUE)
