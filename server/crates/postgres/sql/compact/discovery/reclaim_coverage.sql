SELECT EXISTS (
    SELECT 1
    FROM library.job_posts job_post_states
    WHERE job_id = $1 AND (scan_id <> $2 OR (membership_state = 'unresolved' AND job_state NOT IN ('ownership_skipped','acquisition_skipped')))
) OR EXISTS (
    SELECT 1
    FROM (SELECT e.job_id,e.scan_id,e.pass_number,e.post_id,d->>'shortcode' AS shortcode,(d->>'position')::integer AS position,d->>'pin_state' AS pin_state,(d->>'seen_at')::timestamptz AS seen_at,d->>'membership_state' AS membership_state FROM library.events e CROSS JOIN LATERAL (SELECT library.fact_detail('observed_post',e.source_key) AS d) latest WHERE e.event_type='observed_post') members
    LEFT JOIN library.job_posts states
        ON states.job_id = members.job_id AND states.scan_id = members.scan_id
        AND states.post_id = members.post_id
    WHERE members.job_id = $1 AND members.scan_id = $2
        AND (states.post_id IS NULL OR (members.membership_state = 'unresolved' AND states.job_state NOT IN ('ownership_skipped','acquisition_skipped')))
) OR ($3::bigint > 0 AND EXISTS (
    SELECT 1
    FROM (SELECT e.job_id,e.scan_id,e.pass_number,e.post_id,d->>'shortcode' AS shortcode,(d->>'position')::integer AS position,d->>'pin_state' AS pin_state,(d->>'seen_at')::timestamptz AS seen_at,d->>'membership_state' AS membership_state FROM library.events e CROSS JOIN LATERAL (SELECT library.fact_detail('observed_post',e.source_key) AS d) latest WHERE e.event_type='observed_post') browser_scan_pass_posts
    WHERE job_id = $1 AND scan_id = $2
    GROUP BY pass_number
    HAVING count(*) >= $3
))
