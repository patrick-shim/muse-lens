UPDATE library.job_runs SET state='released',finished_at=clock_timestamp(),error_type='Released',error_message=$1,last_heartbeat_at=clock_timestamp()WHERE id=$2
