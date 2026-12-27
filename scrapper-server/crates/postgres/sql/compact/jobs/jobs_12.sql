UPDATE library.campaigns SET state='exhausted',exhausted_at=clock_timestamp()WHERE id=$1 AND state='open'
