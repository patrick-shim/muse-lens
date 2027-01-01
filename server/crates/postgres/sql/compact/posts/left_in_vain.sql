-- Notes that run $1 left post $2 of job $3 for later, and tells whether that is enough: $4 runs
-- did so since the post was last skipped, and the first of them $5 hours ago or more. A trouble
-- of one evening passes over no post. One that is opened again for a missing photo is noted
-- only, so that it stays counted in its job: rest.sql and give_up_again.sql end it. The events
-- are read before this one is written, so it is added.
WITH post AS (
    SELECT t.post_id, j.profile_id, (SELECT max(p.deferred_at) FROM library.job_posts p
        WHERE p.post_id = t.post_id AND p.job_state = 'acquisition_skipped') AS skipped
    FROM library.job_posts t
    JOIN library.jobs j ON j.id = t.job_id
    WHERE t.job_id = $3 AND t.post_id = $2 AND t.discovery_disposition <> 'missing_photo'
), noted AS (
    INSERT INTO library.events(event_type, source_key, occurred_at, job_id, run_id, profile_id, post_id, detail)
    SELECT 'post_left', jsonb_build_array($2::bigint, $1::uuid)::text, clock_timestamp(), $3, $1, profile_id, $2, '{}'
    FROM library.jobs WHERE id = $3
    ON CONFLICT (event_type, source_key) DO NOTHING
)
SELECT count(*) + 1 >= $4 AND min(e.occurred_at) <= clock_timestamp() - make_interval(hours => $5)
FROM post
JOIN library.events e ON e.event_type = 'post_left' AND e.post_id = post.post_id AND e.run_id <> $1
    AND e.occurred_at > coalesce(post.skipped, '-infinity')
