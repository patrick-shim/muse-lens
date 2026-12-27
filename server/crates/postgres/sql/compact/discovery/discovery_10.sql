UPDATE library.job_posts SET scan_id=$1,updated_at=clock_timestamp()WHERE job_id=$2
