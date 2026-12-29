-- A finished post was dated when it was collected, so it needs no new inspection. One that was
-- skipped is looked at like a new post, also for the range of dates that applies now.
-- $3 has the order of choose.sql, and the position keeps it: 1 is opened first.
INSERT INTO library.job_posts (job_id, scan_id, post_id, discovery_position, discovery_disposition,
    frontier_member, membership_state, job_state, date_action, published_at_utc,
    publication_calendar_date, inspected_at, carousel_complete, created_at, updated_at)
SELECT $1, $2, posts.id, array_position($3::bigint[], posts.id), 'missing_photo', false, 'verified',
    CASE WHEN dated THEN 'actionable' ELSE 'discovered' END,
    CASE WHEN dated THEN 'process' END,
    CASE WHEN dated THEN posts.published_at_utc::timestamptz END,
    CASE WHEN dated THEN posts.publication_calendar_date::date END,
    CASE WHEN dated THEN clock_timestamp() END,
    false, clock_timestamp(), clock_timestamp()
FROM library.posts
JOIN library.jobs ON jobs.id = $1 AND jobs.profile_id = posts.profile_id
CROSS JOIN LATERAL (SELECT posts.status = 'complete' AND posts.published_at_utc IS NOT NULL
    AND posts.publication_calendar_date IS NOT NULL AS dated) known
WHERE posts.id = ANY($3::bigint[])
ON CONFLICT (job_id, post_id) DO NOTHING
