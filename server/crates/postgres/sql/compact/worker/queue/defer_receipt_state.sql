UPDATE library.receipts AS t SET state=$1,
    error_type=$2,
    error_message=$3,
    updated_at=clock_timestamp() WHERE (t.upload_id=$4 AND t.state='publishing') AND (t.kind='asset')
