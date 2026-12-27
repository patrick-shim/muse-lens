UPDATE library.job_runs SET state='failed',finished_at=clock_timestamp(),error_type=$1,error_message=$2,last_heartbeat_at=clock_timestamp()WHERE id=$3
