UPDATE library.job_posts SET job_state='deferred_error',defer_stage=$1,defer_reason=$2,deferred_at=clock_timestamp(),updated_at=clock_timestamp()WHERE job_id=$3 AND post_id=$4
