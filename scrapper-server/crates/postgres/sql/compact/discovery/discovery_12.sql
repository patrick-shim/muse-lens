SELECT mode FROM (SELECT t.scan_id AS id,t.profile_id,t.state AS status,t.error_type,t.error_message,details->>'mode' AS mode FROM library.processing_tasks t WHERE kind='scan') scan_runs WHERE id=$1
