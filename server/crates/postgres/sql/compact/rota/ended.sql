-- Of the profiles $1, which are at most ten: the job of each that ended and that the computer $2
-- worked on last, with the time of that work. A job ended when its browser was done with it,
-- however long the server takes for its photos. One whose last run was of another computer, or
-- that never ran, is not this computer's. Neither is one that was cancelled because this computer
-- began the profile anew: then the new one counts when it ends. Only what ended since $3, a
-- minute before the turn of this computer began, can say anything of that turn or of the next,
-- so the runs of the many jobs of before are not looked up.
-- `nothing`: its profile was looked through, no post was collected, and none is left that the job did
-- not come to. The list names the known ones again, and one whose page fails each time, which is left
-- with its reason, would be opened all day long. A post that was published after the cutoff of the job
-- (see `covered_jobs.sql`), as during a night over which it stood, is left to the next job, and that
-- is not to wait for the next day. A job that failed before, as
-- while the archive or the network was away, says nothing of its profile. The LIMIT keeps it at the posts of the one job.
SELECT DISTINCT ON (jobs.profile_id) jobs.profile_id::bigint AS profile, jobs.id AS job,
       floor(extract(epoch FROM greatest(runs.started_at, runs.last_heartbeat_at)))::bigint AS worked,
       (jobs.browser_sealed_at IS NOT NULL OR jobs.state = 'succeeded') AND jobs.state <> 'cancelled'
           AND (SELECT job_id FROM library.job_posts
                WHERE job_id = jobs.id AND (job_state = 'accepted'
                    OR (job_state = 'deferred_limit' AND defer_reason IS NULL)
                    OR (job_state = 'outside_window' AND published_at_utc > CASE
                        WHEN jobs.started_at = jobs.created_at THEN jobs.created_at
                        ELSE coalesce(asked.created_at, jobs.created_at) END)) LIMIT 1) IS NULL AS nothing
FROM library.jobs LEFT JOIN library.campaigns asked ON asked.id = jobs.campaign_id
JOIN LATERAL (
    SELECT agent_id, started_at, last_heartbeat_at FROM library.job_runs
    WHERE job_runs.job_id = jobs.id ORDER BY attempt_number DESC LIMIT 1
) runs ON runs.agent_id = $2
WHERE jobs.profile_id = ANY($1)
  AND coalesce(jobs.browser_sealed_at, jobs.finished_at) >= to_timestamp($3)
  AND (jobs.browser_sealed_at IS NOT NULL OR jobs.state IN ('succeeded', 'failed', 'cancelled'))
  AND NOT (jobs.state = 'cancelled' AND EXISTS (
      SELECT FROM library.jobs anew JOIN library.campaigns ON campaigns.id = anew.campaign_id
      WHERE anew.profile_id = jobs.profile_id AND campaigns.agent_id = $2
        AND anew.state IN ('queued', 'leased', 'running', 'processing', 'paused')
        AND anew.browser_sealed_at IS NULL))
ORDER BY jobs.profile_id, greatest(runs.started_at, runs.last_heartbeat_at) DESC,
         coalesce(jobs.browser_sealed_at, jobs.finished_at) DESC, jobs.id DESC
