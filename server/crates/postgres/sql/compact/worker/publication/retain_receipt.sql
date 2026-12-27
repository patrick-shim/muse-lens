UPDATE library.receipts AS t SET state='retained',
    verified_file_version_id=$1,
    verification_origin='archive_file',
    terminal_at=clock_timestamp(),
    updated_at=clock_timestamp(),
    error_type=NULL,
    error_message=NULL WHERE (t.id=$2) AND (t.kind='asset')
