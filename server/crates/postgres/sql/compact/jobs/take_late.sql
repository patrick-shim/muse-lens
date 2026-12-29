-- Nobody collected from these chosen profiles for days, so this run of all takes back what it left
-- to their computers. Those that have other work are not taken.
UPDATE library.jobs SET state = 'queued', cancel_requested = false, finished_at = NULL, not_before = clock_timestamp()
WHERE campaign_id = $1 AND profile_id = ANY($2) AND state = 'cancelled' AND started_at IS NULL
    AND NOT EXISTS (SELECT FROM library.jobs other WHERE other.profile_id = jobs.profile_id
        AND other.state IN ('queued', 'leased', 'running', 'processing', 'paused'))
RETURNING id
