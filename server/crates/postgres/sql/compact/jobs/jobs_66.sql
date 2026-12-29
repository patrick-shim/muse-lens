-- The job first, as in jobs_65.sql.
WITH named AS MATERIALIZED (
    SELECT id FROM library.jobs WHERE id = $2 AND campaign_id = $3 FOR UPDATE
)
UPDATE library.job_runs runs SET state = 'interrupted', finished_at = clock_timestamp(),
    error_type = 'LeaseExpired', error_message = 'Client lease expired.'
WHERE runs.id = $1 AND runs.job_id IN (SELECT id FROM named) AND runs.state IN ('leased', 'running')
    AND runs.lease_expires_at <= clock_timestamp()
RETURNING runs.fence_generation
