SELECT sessions.coverage_incomplete
    OR EXISTS (
        SELECT 1
        FROM library.job_posts states
        WHERE states.job_id = sessions.job_id
          AND (states.scan_id <> sessions.scan_id OR
               (states.membership_state = 'unresolved' AND states.job_state NOT IN ('ownership_skipped','acquisition_skipped')))
    )
    OR EXISTS (
        SELECT 1
        FROM (SELECT e.job_id,e.scan_id,e.pass_number,e.post_id,d->>'shortcode' AS shortcode,(d->>'position')::integer AS position,d->>'pin_state' AS pin_state,(d->>'seen_at')::timestamptz AS seen_at,d->>'membership_state' AS membership_state FROM library.events e CROSS JOIN LATERAL (SELECT library.fact_detail('observed_post',e.source_key) AS d) latest WHERE e.event_type='observed_post') members
        LEFT JOIN library.job_posts states
          ON states.job_id = members.job_id AND states.scan_id = members.scan_id
          AND states.post_id = members.post_id
        WHERE members.job_id = sessions.job_id AND members.scan_id = sessions.scan_id
          AND members.pass_number = $2
          AND (states.post_id IS NULL OR
               (members.membership_state = 'unresolved' AND states.job_state NOT IN ('ownership_skipped','acquisition_skipped')))
    )
FROM (SELECT j.*,j.id AS job_id,j.current_run_id AS run_id FROM library.jobs j WHERE j.current_run_id IS NOT NULL) sessions
WHERE sessions.job_id = $1
