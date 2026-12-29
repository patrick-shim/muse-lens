UPDATE library.jobs SET state = 'cancelled', cancel_requested = true, finished_at = clock_timestamp()
WHERE id = ANY($1) AND state IN ('queued', 'paused') AND finished_at IS NULL
