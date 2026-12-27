SELECT pass_number, reload_id, last_batch_sequence, reached_end,
       discovery_closed, coverage_incomplete, canonical_shortcode_count,
       canonical_shortcode_sha256
FROM (SELECT t.*, (details->>'reload_id')::uuid AS reload_id,(details->>'last_batch_sequence')::integer AS last_batch_sequence,(details->>'discovery_closed')::boolean AS discovery_closed,(details->>'reached_end')::boolean AS reached_end,(details->>'coverage_incomplete')::boolean AS coverage_incomplete,(details->>'canonical_shortcode_count')::integer AS canonical_shortcode_count,details->>'canonical_shortcode_sha256' AS canonical_shortcode_sha256 FROM library.processing_tasks t WHERE kind='scan_pass') browser_scan_passes
WHERE job_id = $1 AND scan_id = $2
ORDER BY pass_number
FOR UPDATE
