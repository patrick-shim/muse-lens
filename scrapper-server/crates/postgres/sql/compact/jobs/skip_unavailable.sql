-- Unfinished work of a run of all profiles whose profile is off or was removed ends here, so
-- that it holds up nobody. What was accepted stays, and the next job of the profile goes on
-- with the posts that are not finished. A run of one profile keeps its job and waits.
WITH ended AS (
    SELECT jobs.id FROM library.jobs
    JOIN library.campaigns ON campaigns.id = jobs.campaign_id AND campaigns.profile_username IS NULL
    JOIN library.profiles ON profiles.id = jobs.profile_id
    WHERE jobs.state IN ('queued', 'paused') AND NOT jobs.cancel_requested AND jobs.finished_at IS NULL
        AND (NOT profiles.enabled OR profiles.archived_at IS NOT NULL OR profiles.deleted_at IS NOT NULL)
        AND NOT EXISTS (SELECT FROM library.job_runs runs WHERE runs.job_id = jobs.id AND runs.state IN ('leased', 'running'))
    ORDER BY jobs.id
    FOR UPDATE OF jobs SKIP LOCKED
)
UPDATE library.jobs SET state = 'cancelled', cancel_requested = true, finished_at = clock_timestamp()
FROM ended WHERE jobs.id = ended.id
RETURNING jobs.id
