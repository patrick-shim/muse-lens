UPDATE library.job_runs SET state='running',progress=$1,last_heartbeat_at=clock_timestamp(),lease_expires_at=clock_timestamp()+make_interval(secs=>$2)WHERE id=$3 RETURNING lease_expires_at
