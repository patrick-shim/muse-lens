UPDATE library.jobs SET state='leased',started_at=COALESCE(started_at,clock_timestamp())WHERE id=$1
