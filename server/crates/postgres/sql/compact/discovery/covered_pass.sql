SELECT seen.detail->>'shortcode' AS shortcode, latest.detail->>'pin_state' AS pin_state
FROM library.events seen
CROSS JOIN LATERAL (SELECT library.fact_detail('observed_post', seen.source_key) AS detail) latest
WHERE seen.event_type = 'observed_post' AND seen.job_id = $1 AND seen.scan_id = $2
  AND seen.pass_number = $3
ORDER BY (latest.detail->>'position')::integer, seen.post_id
