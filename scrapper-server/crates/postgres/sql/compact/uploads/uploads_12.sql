UPDATE library.receipts SET upload_id=$1,state=$2,last_run_id=$3,updated_at=clock_timestamp()WHERE kind='asset' AND id=$4
