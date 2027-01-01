-- Every registered profile that is on, with the job of it that ended last, and the computer whose
-- work on it was begun and is not over. A job ended when its browser was done with it, however
-- long the server takes for its photos. One that never began is nobody's work.
SELECT profiles.id::bigint AS id, profiles.username, ended.id AS ended, begun.computer AS open
FROM library.profiles
LEFT JOIN LATERAL (
    SELECT jobs.id FROM library.jobs
    WHERE jobs.profile_id = profiles.id
      AND (jobs.browser_sealed_at IS NOT NULL OR jobs.state IN ('succeeded', 'failed', 'cancelled'))
    ORDER BY coalesce(jobs.browser_sealed_at, jobs.finished_at) DESC, jobs.id DESC LIMIT 1
) ended ON true
LEFT JOIN LATERAL (
    SELECT runs.agent_id AS computer FROM library.jobs
    JOIN library.job_runs runs ON runs.job_id = jobs.id
    WHERE jobs.profile_id = profiles.id AND jobs.started_at IS NOT NULL
      AND jobs.browser_sealed_at IS NULL AND jobs.state IN ('queued', 'leased', 'running', 'paused')
    ORDER BY runs.attempt_number DESC LIMIT 1
) begun ON true
WHERE profiles.enabled AND profiles.archived_at IS NULL AND profiles.deleted_at IS NULL
