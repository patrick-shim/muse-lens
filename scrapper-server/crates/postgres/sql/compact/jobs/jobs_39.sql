UPDATE library.job_posts SET job_state='accepted',updated_at=clock_timestamp()WHERE job_id=$1 AND date_action='process'AND job_state='actionable'
