UPDATE library.job_posts SET job_state='ownership_skipped',frontier_member=FALSE,updated_at=clock_timestamp() WHERE job_id=$1 AND post_id=$2
