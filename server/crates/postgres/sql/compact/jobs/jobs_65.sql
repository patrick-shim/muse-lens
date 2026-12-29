-- The job first and then its run, as every request of a computer takes them. The other way round
-- a computer that wakes up and one that asks for work can wait for each other.
WITH over AS MATERIALIZED (
    SELECT jobs.id FROM library.jobs
    WHERE EXISTS (SELECT FROM library.job_runs runs WHERE runs.job_id = jobs.id
        AND runs.state IN ('leased', 'running') AND runs.lease_expires_at <= clock_timestamp())
    ORDER BY jobs.id FOR UPDATE OF jobs
)
UPDATE library.job_runs SET state = 'interrupted', finished_at = clock_timestamp(),
    error_type = 'LeaseExpired', error_message = 'Client lease expired.'
WHERE job_id IN (SELECT id FROM over) AND state IN ('leased', 'running')
    AND lease_expires_at <= clock_timestamp()
RETURNING id, job_id, fence_generation
