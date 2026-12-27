SELECT count(*) = $3::bigint
    AND COALESCE(bool_and(reached_end AND NOT coverage_incomplete
        AND CASE WHEN pass_number < $4 THEN discovery_closed ELSE NOT discovery_closed END
        AND CASE WHEN $3 = 1 THEN reload_id IS NULL ELSE reload_id IS NOT NULL END), false)
    AND count(*) FILTER (WHERE pass_number = $4) = 1
    AND ($3 = 1 OR count(DISTINCT reload_id) = $3)
FROM (SELECT t.*, (details->>'reload_id')::uuid AS reload_id,(details->>'last_batch_sequence')::integer AS last_batch_sequence,(details->>'discovery_closed')::boolean AS discovery_closed,(details->>'reached_end')::boolean AS reached_end,(details->>'coverage_incomplete')::boolean AS coverage_incomplete,(details->>'canonical_shortcode_count')::integer AS canonical_shortcode_count,details->>'canonical_shortcode_sha256' AS canonical_shortcode_sha256 FROM library.processing_tasks t WHERE kind='scan_pass') browser_scan_passes
WHERE job_id = $1 AND scan_id = $2
