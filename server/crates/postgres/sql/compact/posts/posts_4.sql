-- How many posts job $1 opened so far, whatever came of them. Its limit is for these, so that
-- a job asks for so many pages and no more. A post that an earlier run left in vain waits like
-- one that nobody opened, and counts by the note of that. One that is opened again for a
-- missing photo counts once the job has something of it.
SELECT count(*)
FROM library.job_posts t
JOIN library.jobs j ON j.id = t.job_id
CROSS JOIN LATERAL (SELECT t.discovery_disposition = 'missing_photo' AS again) kind
WHERE t.job_id = $1 AND t.scan_id = $2 AND (
    (NOT again AND t.inspected_at IS NOT NULL AND t.job_state IN ('actionable', 'accepted', 'outside_window'))
    -- Thrown away by this job. One that an earlier job threw away was not opened again.
    OR (t.job_state = 'ownership_skipped' AND t.inspected_at IS NOT NULL)
    -- The limit was full when its page had been read.
    OR (t.job_state = 'deferred_limit' AND t.published_at_utc IS NOT NULL)
    OR t.job_state = 'deferred_error'
    OR (again AND t.job_state = 'accepted')
    -- Not a skip of before that the job only remembers.
    OR (t.job_state = 'acquisition_skipped' AND t.deferred_at >= j.started_at)
    OR EXISTS (SELECT FROM library.events e
        WHERE e.event_type = 'post_left' AND e.job_id = t.job_id AND e.post_id = t.post_id)
    OR (again AND EXISTS (SELECT FROM library.receipts r
        JOIN library.post_photos a ON a.id = r.asset_id
        WHERE r.job_id = t.job_id AND a.post_id = t.post_id)))
