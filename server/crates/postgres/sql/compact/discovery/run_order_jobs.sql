-- Every started job of these profiles, newest first. "closed" and "reached_end" as in
-- covered_jobs.sql, but read once for all jobs, because a run of all profiles waits for it.
WITH chosen AS MATERIALIZED (
    SELECT id, profile_id, job_type, current_run_id, started_at, created_at
    FROM library.jobs WHERE profile_id = ANY($1) AND started_at IS NOT NULL
), closed AS MATERIALIZED (
    SELECT passes.job_id, bool_or((passes.details->>'reached_end')::boolean) AS reached_end
    FROM library.processing_tasks passes
    JOIN library.processing_tasks scans ON scans.kind = 'scan' AND scans.scan_id = passes.scan_id
    WHERE passes.kind = 'scan_pass' AND passes.job_id IN (SELECT id FROM chosen)
      AND (passes.details->>'discovery_closed')::boolean
      AND passes.pass_number = CASE scans.details->>'mode' WHEN 'full_rescan' THEN 2 ELSE 1 END
    GROUP BY passes.job_id
)
SELECT chosen.id, chosen.profile_id::bigint AS profile_id, chosen.job_type,
       chosen.started_at,
       CASE WHEN closed.job_id IS NOT NULL
            THEN runs.resolved_config->'selection'->>'date_from' END AS date_from,
       closed.job_id IS NOT NULL AS closed,
       COALESCE(closed.reached_end, false) AS reached_end
FROM chosen
LEFT JOIN closed ON closed.job_id = chosen.id
LEFT JOIN library.job_runs runs ON runs.id = chosen.current_run_id AND runs.job_id = chosen.id
ORDER BY chosen.created_at DESC, chosen.id DESC
