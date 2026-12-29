-- The lease is looked at after the row is ours: the wait for it can outlive the lease.
WITH parent AS MATERIALIZED (SELECT jobs.id,jobs.cancel_requested FROM library.jobs jobs
  JOIN library.job_runs runs ON runs.job_id=jobs.id WHERE runs.id=$1 FOR UPDATE OF jobs),
 locked AS MATERIALIZED (SELECT runs.*,parent.cancel_requested FROM parent
  JOIN library.job_runs runs ON runs.job_id=parent.id WHERE runs.id=$1 FOR UPDATE OF runs)
SELECT *,lease_expires_at>clock_timestamp() AS lease_live FROM locked
