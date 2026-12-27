UPDATE library.receipts SET state='awaiting_upload',last_run_id=$1,updated_at=clock_timestamp() WHERE kind='asset' AND id=$2
