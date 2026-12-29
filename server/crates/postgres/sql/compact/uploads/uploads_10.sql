SELECT (detail->>'upload_id')::uuid AS upload_id FROM library.events WHERE event_type='attached_upload' AND job_id=$1 AND asset_id=$2 ORDER BY id DESC LIMIT 1
