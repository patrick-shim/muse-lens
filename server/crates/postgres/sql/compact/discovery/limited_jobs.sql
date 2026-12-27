-- Which of these jobs are "limited" in the sense of covered_jobs.sql.
SELECT jobs.id
FROM library.jobs jobs
JOIN library.job_runs runs ON runs.id = jobs.current_run_id AND runs.job_id = jobs.id
WHERE jobs.id = ANY($1) AND EXISTS (
    SELECT 1 FROM library.job_posts states
    JOIN library.processing_tasks passes ON passes.kind = 'scan_pass' AND passes.job_id = jobs.id
    JOIN library.processing_tasks scans ON scans.kind = 'scan' AND scans.scan_id = passes.scan_id
    JOIN library.events seen ON seen.event_type = 'discovery'
        AND seen.source_key = jsonb_build_array(passes.scan_id, states.post_id)::text
    WHERE states.job_id = jobs.id
      AND (passes.details->>'discovery_closed')::boolean
      AND passes.pass_number = CASE scans.details->>'mode' WHEN 'full_rescan' THEN 2 ELSE 1 END
      AND (states.job_state = 'deferred_limit'
           OR (states.job_state = 'discovered'
               AND (runs.resolved_config->'run'->>'post_limit')::bigint > 0)))
