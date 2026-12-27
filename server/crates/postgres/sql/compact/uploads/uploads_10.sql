SELECT upload_id FROM (SELECT job_id,asset_id,(detail->>'upload_id')::uuid AS upload_id FROM library.events WHERE event_type='attached_upload') WHERE job_id=$1 AND asset_id=$2
