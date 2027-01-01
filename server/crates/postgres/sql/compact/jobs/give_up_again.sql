-- Job $1 has a limit on its posts and ends. A post that it opened again and whose page failed does
-- not hold the job. A skipped one of which the job has nothing is skipped as before. A finished one
-- stays finished: a photo that the job has of it is kept, and one that it has not is missing as
-- before. Photos on their way still hold the job, which jobs_37.sql and jobs_38.sql ask. Both count this try, so that
-- candidates.sql comes to an end with them. rest.sql does the same for a job that goes on.
UPDATE library.job_posts t
SET job_state = CASE WHEN posts.status = 'complete' AND NOT photos.stuck THEN 'history_terminal'
        ELSE 'acquisition_skipped' END,
    frontier_member = false, updated_at = clock_timestamp(),
    defer_stage = CASE WHEN posts.status = 'complete' THEN t.defer_stage ELSE prior.defer_stage END,
    defer_reason = CASE WHEN posts.status = 'complete' THEN t.defer_reason ELSE prior.defer_reason END
FROM library.jobs j
JOIN library.job_runs run ON run.id = j.current_run_id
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
  AND (run.resolved_config #>> '{run,post_limit}')::bigint > 0
  AND t.job_state = 'deferred_error' AND t.discovery_disposition = 'missing_photo' AND t.membership_state = 'verified'
  AND (posts.status = 'complete' OR (prior.defer_reason IS NOT NULL
      AND NOT EXISTS (SELECT FROM library.receipts r JOIN library.post_photos a ON a.id = r.asset_id
          WHERE r.job_id = t.job_id AND a.post_id = t.post_id)))
