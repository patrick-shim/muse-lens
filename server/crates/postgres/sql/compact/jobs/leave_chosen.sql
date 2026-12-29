-- Work of this run of all profiles that nobody began, for profiles that a computer collects from by
-- itself. It ends here, so that they are not collected twice.
UPDATE library.jobs SET state = 'cancelled', cancel_requested = true, finished_at = clock_timestamp()
WHERE campaign_id = $1 AND profile_id = ANY($2) AND state = 'queued' AND started_at IS NULL
RETURNING id
