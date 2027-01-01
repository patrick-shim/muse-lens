-- Job $1 leaves the posts $2 to the next job. Their pages stay closed, so it knows no date of them.
UPDATE library.job_posts
SET job_state = 'deferred_limit', date_action = 'deferred_limit', published_at_utc = NULL,
    publication_calendar_date = NULL, inspected_at = clock_timestamp(), updated_at = clock_timestamp()
WHERE job_id = $1 AND post_id = ANY($2::bigint[])
