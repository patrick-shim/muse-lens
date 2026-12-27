UPDATE library.job_posts SET job_state='actionable',updated_at=clock_timestamp() WHERE job_id=$1 AND post_id=$2
