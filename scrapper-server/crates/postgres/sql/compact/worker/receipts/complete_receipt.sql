UPDATE library.receipts AS t SET state=$1,
    candidate_filename=$2,
    verified_file_version_id=COALESCE($3,t.verified_file_version_id),
    verification_origin=CASE WHEN $4 THEN 'archive_file' ELSE t.verification_origin END,
    terminal_at=CASE WHEN $5='retained' THEN clock_timestamp() ELSE NULL END,
    error_type=NULL,
    error_message=NULL,
    updated_at=clock_timestamp() WHERE (t.id=$6) AND (t.kind='asset')
