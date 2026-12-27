SELECT id,agent_id,browser_name,resolved_config,resolved_config_sha256 FROM library.job_runs WHERE job_id=$1 ORDER BY attempt_number DESC LIMIT 1 FOR UPDATE
