UPDATE library.job_posts SET job_state=$1,date_action=$2,published_at_utc=$3,publication_calendar_date=$4,inspected_at=clock_timestamp(),updated_at=clock_timestamp()WHERE job_id=$5 AND post_id=$6
