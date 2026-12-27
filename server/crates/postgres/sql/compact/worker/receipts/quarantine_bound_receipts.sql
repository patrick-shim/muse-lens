UPDATE library.receipts AS t SET state='quarantined',
    verified_file_version_id=NULL,
    verification_origin=NULL,
    terminal_at=NULL,
    error_type=$1,
    error_message=$2,
    updated_at=clock_timestamp() WHERE (t.id=$3) AND (t.kind='asset')
