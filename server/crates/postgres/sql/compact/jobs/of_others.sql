-- Unfinished work for these profiles that this computer does not go on with by itself. Without $3
-- the owner chose the profile, and this is also what this computer itself began and knows nothing
-- of any more, for example because its files were lost. In a run of all $3 is how long another
-- computer has to be away, unless the owner took it out. Of its own work this one then keeps what
-- it started, and with $4 only what it says that it can still go on with.
SELECT jobs.id, jobs.state, campaigns.agent_id AS computer
FROM library.jobs
JOIN library.campaigns ON campaigns.id = jobs.campaign_id
JOIN library.clients ON clients.id = campaigns.agent_id
WHERE jobs.profile_id = ANY($2) AND jobs.state IN ('queued', 'leased', 'running', 'processing', 'paused')
    AND CASE
        WHEN campaigns.agent_id = $1 THEN jobs.state NOT IN ('leased', 'running')
            AND ($3::float8 IS NULL OR jobs.started_at IS NULL OR campaigns.id <> ALL($4::uuid[]))
        ELSE $3::float8 IS NULL OR clients.revoked_at IS NOT NULL
            OR coalesce(clients.last_seen_at, clients.created_at) < clock_timestamp() - make_interval(secs => $3)
    END
ORDER BY jobs.id
FOR UPDATE OF jobs
