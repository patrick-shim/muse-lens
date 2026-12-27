UPDATE library.receipts AS t SET state='deferred_error',
    error_type='AttemptsExhausted',
    error_message='Archive verification retry limit was exhausted.',
    updated_at=clock_timestamp() WHERE (t.id=$1 AND t.state='verifying_existing') AND (t.kind='asset')
