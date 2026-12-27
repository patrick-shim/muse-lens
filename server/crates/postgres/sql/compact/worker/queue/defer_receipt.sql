UPDATE library.receipts AS t SET state='deferred_error',
    error_type='AttemptsExhausted',
    error_message='Processor retry limit was exhausted.',
    updated_at=clock_timestamp() WHERE (t.upload_id=$1 AND t.state='publishing') AND (t.kind='asset')
