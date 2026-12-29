-- The clock of the database was ahead and is right again: what was to wait for seconds would now
-- wait for hours. No wait and no lease here is ever as long as two hours. $1 seconds are a lease,
-- which a holder that lives renews long before its end.
WITH tasks AS (
    UPDATE library.processing_tasks SET not_before=least(not_before,clock_timestamp()),
        lease_expires_at=least(lease_expires_at,clock_timestamp()+make_interval(secs=>$1))
    WHERE finished_at IS NULL
      AND greatest(not_before,lease_expires_at)>clock_timestamp()+interval '2 hours'
    RETURNING 1
), jobs AS (
    UPDATE library.jobs SET not_before=clock_timestamp()
    WHERE state='queued' AND not_before>clock_timestamp()+interval '2 hours'
    RETURNING 1
), runs AS (
    UPDATE library.job_runs SET lease_expires_at=clock_timestamp()+make_interval(secs=>$1)
    WHERE state IN ('leased','running') AND lease_expires_at>clock_timestamp()+interval '2 hours'
    RETURNING 1
)
SELECT (SELECT count(*) FROM tasks)+(SELECT count(*) FROM jobs)+(SELECT count(*) FROM runs)
