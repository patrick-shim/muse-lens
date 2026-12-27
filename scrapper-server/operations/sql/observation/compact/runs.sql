SELECT id,state,fence_generation,resolved_config,resolved_config_sha256,storage_snapshot,
       state IN('leased','running') AND lease_expires_at>clock_timestamp() AS live_lease
FROM library.job_runs WHERE job_id=$1 ORDER BY attempt_number,id LIMIT $2
