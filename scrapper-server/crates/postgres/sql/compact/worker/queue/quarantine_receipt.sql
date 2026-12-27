UPDATE library.receipts AS t SET state='quarantined',
    error_type=$1,
    error_message=$2,
    updated_at=clock_timestamp() WHERE (t.upload_id=$3 AND t.state='publishing') AND (t.kind='asset')
