-- Job $1 goes on in run $2. A skipped post that it opened again and that failed for now is
-- skipped as before, with this try counted, so that it does not keep the job from its end.
UPDATE library.job_posts t SET job_state = 'acquisition_skipped', frontier_member = false,
    defer_stage = prior.defer_stage, defer_reason = prior.defer_reason, updated_at = clock_timestamp()
FROM library.jobs j, library.posts, library.job_runs run, LATERAL (
    SELECT p.defer_stage, p.defer_reason FROM library.job_posts p
    JOIN library.jobs before ON before.id = p.job_id AND before.profile_id = j.profile_id
    WHERE p.post_id = posts.id AND p.job_state = 'acquisition_skipped'
    ORDER BY p.deferred_at DESC, p.job_id LIMIT 1) prior
WHERE t.job_id = $1 AND j.id = t.job_id AND posts.id = t.post_id AND run.id = $2 AND run.job_id = $1
  AND t.job_state = 'deferred_error' AND t.discovery_disposition = 'missing_photo'
  AND posts.status <> 'complete' AND t.deferred_at < run.started_at
