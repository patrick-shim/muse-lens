UPDATE library.receipts SET state='publishing',last_run_id=$1,updated_at=clock_timestamp() WHERE kind='asset' AND id=$2
