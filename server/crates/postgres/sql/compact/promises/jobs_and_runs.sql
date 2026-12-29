-- A computer works on a job exactly while the job says so.
SELECT 'job ' || j.id AS id FROM library.jobs j
LEFT JOIN library.job_runs r ON r.job_id = j.id AND r.state IN ('leased', 'running')
WHERE (j.state IN ('leased', 'running')) <> (r.id IS NOT NULL)
