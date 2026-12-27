SELECT COALESCE(MAX(attempt_number),0)::bigint+1 AS attempt,COALESCE(MAX(fence_generation),0)+1 AS fence FROM library.job_runs WHERE job_id=$1
