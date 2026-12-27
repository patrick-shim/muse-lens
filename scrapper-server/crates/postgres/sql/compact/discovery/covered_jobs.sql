-- Every started job of a profile, oldest first, with its scans whose coverage closed.
-- A full rescan closes with its second pass. "limited" means that the post limit
-- left out a post that these scans saw, or still may because it was not opened yet.
SELECT jobs.id, jobs.job_type,
       CASE WHEN jobs.started_at = jobs.created_at THEN jobs.created_at
            ELSE COALESCE(campaigns.created_at, jobs.created_at) END AS cutoff,
       runs.resolved_config->'selection'->>'date_from' AS date_from,
       runs.resolved_config->'selection'->>'date_to' AS date_to,
       COALESCE(closed.scans, '{}') AS scans,
       COALESCE(closed.reached_end, false) AS reached_end,
       EXISTS (SELECT 1 FROM library.job_posts states
               CROSS JOIN unnest(closed.scans) scan(id)
               JOIN library.events seen ON seen.event_type = 'discovery'
                   AND seen.source_key = jsonb_build_array(scan.id, states.post_id)::text
               WHERE states.job_id = jobs.id
                 AND (states.job_state = 'deferred_limit'
                      OR (states.job_state = 'discovered'
                          AND (runs.resolved_config->'run'->>'post_limit')::bigint > 0))) AS limited
FROM library.jobs jobs
LEFT JOIN library.campaigns campaigns ON campaigns.id = jobs.campaign_id
LEFT JOIN library.job_runs runs ON runs.id = jobs.current_run_id AND runs.job_id = jobs.id
LEFT JOIN LATERAL (
    SELECT array_agg(passes.scan_id ORDER BY passes.scan_id) AS scans,
           bool_or((passes.details->>'reached_end')::boolean) AS reached_end
    FROM library.processing_tasks passes
    JOIN library.processing_tasks scans ON scans.kind = 'scan' AND scans.scan_id = passes.scan_id
    WHERE passes.kind = 'scan_pass' AND passes.job_id = jobs.id
      AND (passes.details->>'discovery_closed')::boolean
      AND passes.pass_number = CASE scans.details->>'mode' WHEN 'full_rescan' THEN 2 ELSE 1 END
) closed ON true
WHERE jobs.profile_id = $1 AND jobs.started_at IS NOT NULL
ORDER BY jobs.created_at, jobs.id
