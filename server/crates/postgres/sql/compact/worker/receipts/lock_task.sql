-- The lease is looked at after the row is ours: the wait for it can outlive the lease.
WITH task AS MATERIALIZED (SELECT * FROM library.processing_tasks WHERE id=$1 AND receipt_id=$2 AND kind='verify' FOR UPDATE)
SELECT *,lease_expires_at>clock_timestamp() AS lease_live FROM task
