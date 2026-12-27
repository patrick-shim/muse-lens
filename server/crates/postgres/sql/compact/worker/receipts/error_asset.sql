UPDATE library.post_photos AS t SET status='error',
    last_error_type=$1,
    last_error_message=$2,
    updated_at=$3 WHERE (t.location_id=$4) AND (TRUE)
