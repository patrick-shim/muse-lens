UPDATE library.job_runs SET state='succeeded',progress=$1,finished_at=clock_timestamp(),last_heartbeat_at=clock_timestamp()WHERE id=$2
