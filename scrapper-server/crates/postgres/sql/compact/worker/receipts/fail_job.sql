UPDATE library.jobs AS t SET state='failed',
    finished_at=clock_timestamp(),
    last_error_type=$1,
    last_error_message=$2 WHERE (t.id=$3 AND t.state NOT IN ('failed','cancelled')) AND (TRUE)
