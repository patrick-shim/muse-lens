UPDATE library.post_photos AS t SET status='error',
    last_error_type=$1,
    last_error_message=$2,
    last_verified_at=$3,
    updated_at=$4 WHERE (t.id=$5) AND (TRUE)
