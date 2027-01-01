-- Job $1 has a limit on its posts and ends. A post whose page failed, and of which the job has
-- nothing, goes to the next job like the posts that were not opened, so that it does not hold
-- this one. The note of the failure stays, and the post is opened last the next time. One with a
-- date has photos of this job and holds it as before.
UPDATE library.job_posts t
SET job_state = 'deferred_limit', date_action = 'deferred_limit', inspected_at = clock_timestamp(),
    updated_at = clock_timestamp()
FROM library.jobs j
JOIN library.job_runs run ON run.id = j.current_run_id
WHERE t.job_id = $1 AND j.id = t.job_id AND (run.resolved_config #>> '{run,post_limit}')::bigint > 0
  AND t.job_state = 'deferred_error' AND t.date_action IS NULL AND t.published_at_utc IS NULL
  AND t.discovery_disposition <> 'missing_photo' AND t.membership_state = 'verified'
