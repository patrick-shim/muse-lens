UPDATE library.job_posts SET carousel_complete=TRUE,expected_assets=$1,job_state='accepted',updated_at=clock_timestamp()WHERE job_id=$2 AND post_id=$3
