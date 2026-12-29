-- The lease is looked at after the row is ours: the wait for it can outlive the lease.
WITH task AS MATERIALIZED (SELECT * FROM library.processing_tasks WHERE id=$1 AND kind='publish' FOR UPDATE)
SELECT state,worker_id,fence_generation,lease_token_sha256,lease_expires_at>clock_timestamp() AS lease_live,pending_archive_proof FROM task
