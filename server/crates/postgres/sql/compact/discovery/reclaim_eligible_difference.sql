SELECT EXISTS (
    SELECT members.shortcode
    FROM (SELECT e.job_id,e.scan_id,e.pass_number,e.post_id,d->>'shortcode' AS shortcode,(d->>'position')::integer AS position,d->>'pin_state' AS pin_state,(d->>'seen_at')::timestamptz AS seen_at,d->>'membership_state' AS membership_state FROM library.events e CROSS JOIN LATERAL (SELECT library.fact_detail('observed_post',e.source_key) AS d) latest WHERE e.event_type='observed_post') members
    JOIN library.job_posts states
        ON states.job_id = members.job_id AND states.scan_id = members.scan_id
        AND states.post_id = members.post_id
    WHERE members.job_id = $1 AND members.scan_id = $2
        AND states.job_state NOT IN ('ownership_skipped','acquisition_skipped')
        -- One that the job left has no date yet and is not compared, as in discovery_24.sql.
        AND (states.job_state <> 'deferred_limit' OR states.published_at_utc IS NOT NULL)
        AND (states.published_at_utc IS NULL OR states.published_at_utc <= $3)
    GROUP BY members.shortcode
    HAVING count(*) <> 2
)
