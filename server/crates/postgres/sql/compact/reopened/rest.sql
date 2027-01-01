-- Job $1 goes on in run $2. A post that it opened again and that failed for now does not keep the
-- job from its end: a skipped one is skipped as before, and a finished one stays finished once $3
-- runs of the job tried it. The same number ends one whose skip of before is no longer written
-- down. A photo that the job has of it is kept, and one that it has not is missing as before. Each
-- counts as a try, and a later job tries again. give_up_again.sql does the same when a job with a
-- limit ends, without waiting for so many runs.
UPDATE library.job_posts t
SET job_state = CASE WHEN posts.status = 'complete' AND NOT photos.stuck THEN 'history_terminal'
        ELSE 'acquisition_skipped' END,
    frontier_member = false, updated_at = clock_timestamp(),
    defer_stage = CASE WHEN posts.status <> 'complete' AND prior.defer_reason IS NOT NULL THEN prior.defer_stage
        ELSE t.defer_stage END,
    defer_reason = CASE WHEN posts.status <> 'complete' AND prior.defer_reason IS NOT NULL THEN prior.defer_reason
        ELSE t.defer_reason END
FROM library.jobs j
JOIN library.job_runs run ON run.id = $2 AND run.job_id = j.id
JOIN library.job_posts again ON again.job_id = j.id
JOIN library.posts ON posts.id = again.post_id
LEFT JOIN LATERAL (
    SELECT p.defer_stage, p.defer_reason FROM library.job_posts p
    JOIN library.jobs before ON before.id = p.job_id AND before.profile_id = j.profile_id
    WHERE p.post_id = posts.id AND p.job_state = 'acquisition_skipped'
    ORDER BY p.deferred_at DESC, p.job_id LIMIT 1) prior ON true
CROSS JOIN LATERAL (
    -- A photo of it that the job named and whose bytes never came, or that failed. Nobody brings it
    -- any more, and only a skipped post does not wait for it.
    SELECT EXISTS (SELECT FROM library.receipts r JOIN library.post_photos a ON a.id = r.asset_id
        WHERE r.kind = 'asset' AND r.job_id = j.id AND a.post_id = posts.id
          AND (r.state IN ('deferred_error', 'quarantined') OR (r.state IN ('awaiting_analysis', 'awaiting_upload')
              AND NOT EXISTS (SELECT FROM library.processing_tasks u WHERE u.kind = 'upload' AND u.id = r.upload_id
                  AND u.details->>'staged_at' IS NOT NULL)))) AS stuck) photos
WHERE j.id = $1 AND t.job_id = j.id AND t.post_id = again.post_id
  AND t.job_state = 'deferred_error' AND t.discovery_disposition = 'missing_photo'
  AND t.deferred_at < run.started_at
  AND ((posts.status <> 'complete' AND prior.defer_reason IS NOT NULL)
      OR $3 <= (SELECT count(*) FROM library.events e
          WHERE e.event_type = 'post_left' AND e.job_id = t.job_id AND e.post_id = t.post_id))
