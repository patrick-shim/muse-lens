-- What decides the order of the posts of job $1, as it was when its present run began. Nothing
-- that this run does changes an answer: the app compares the order at the end of the run.
SELECT t.post_id, p.shortcode, t.discovery_position, again AS reopened,
    -- An earlier run has something of it.
    CASE WHEN again
        THEN EXISTS (SELECT FROM library.receipts r JOIN library.post_photos a ON a.id = r.asset_id
            WHERE r.job_id = t.job_id AND a.post_id = t.post_id AND r.created_run_id <> run.id)
        ELSE t.job_state <> 'deferred_limit' AND coalesce(t.inspected_at < run.started_at, false) END AS begun,
    -- The list of the profile had been read to its end before. The column is text, and what an old
    -- version left there may be no time. Such a post was there before.
    coalesce(CASE WHEN pg_input_is_valid(p.discovered_at, 'timestamptz') THEN p.discovered_at::timestamptz END > (SELECT min(pass.finished_at)
        FROM library.processing_tasks pass
        JOIN library.jobs earlier ON earlier.id = pass.job_id
        WHERE pass.kind = 'scan_pass' AND earlier.profile_id = j.profile_id
          AND (pass.details->>'discovery_closed')::boolean AND (pass.details->>'reached_end')::boolean), false)
        AS appeared_later,
    NOT again AND EXISTS (SELECT FROM library.events e
        WHERE e.event_type = 'post_left' AND e.post_id = t.post_id AND e.run_id <> run.id) AS failed
FROM library.job_posts t
JOIN library.posts p ON p.id = t.post_id
JOIN library.jobs j ON j.id = t.job_id
JOIN library.job_runs run ON run.id = j.current_run_id
CROSS JOIN LATERAL (SELECT t.discovery_disposition = 'missing_photo' AS again) kind
WHERE t.job_id = $1 AND t.job_state <> 'history_terminal'
