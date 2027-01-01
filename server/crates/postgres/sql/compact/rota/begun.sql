-- The work that was begun and is not over: its profile, the computer of its last run, and when
-- that computer last worked on it. A job that never began is nobody's work. There is at most one
-- such job for a profile, so this reads the few jobs that are active and never those that ended.
SELECT jobs.profile_id::bigint AS profile, runs.agent_id AS computer,
       floor(extract(epoch FROM greatest(runs.started_at, runs.last_heartbeat_at)))::bigint AS worked
FROM library.jobs
JOIN LATERAL (
    SELECT agent_id, started_at, last_heartbeat_at FROM library.job_runs
    WHERE job_runs.job_id = jobs.id ORDER BY attempt_number DESC LIMIT 1
) runs ON true
WHERE jobs.state IN ('queued', 'leased', 'running', 'paused')
  AND jobs.started_at IS NOT NULL AND jobs.browser_sealed_at IS NULL
