UPDATE library.processing_tasks AS t SET last_heartbeat_at=clock_timestamp(),
    lease_expires_at=clock_timestamp()+make_interval(secs=>$1) WHERE (t.id=$2) AND (t.kind='publish')
