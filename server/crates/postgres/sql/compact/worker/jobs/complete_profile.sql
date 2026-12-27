UPDATE library.profiles AS t SET scan_finished=true,
    last_scan_completed_at=$1,
    updated_at=$2 WHERE (t.id=$3) AND (TRUE)
