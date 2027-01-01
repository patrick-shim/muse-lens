SELECT current_run_id AS run_id, scan_id, discovery_closed,
       (SELECT scans.details->>'mode' FROM library.processing_tasks scans
        WHERE scans.kind = 'scan' AND scans.scan_id = jobs.scan_id) AS mode
FROM library.jobs WHERE current_run_id IS NOT NULL AND id = $1 FOR UPDATE
