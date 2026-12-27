UPDATE library.jobs SET state=$1,finished_at=CASE WHEN $1='cancelled'THEN clock_timestamp()ELSE NULL END WHERE id=$2
