UPDATE library.jobs SET selection_weight=$4 WHERE id=$6 AND campaign_id=$1 AND profile_id=$2 AND campaign_position=$3 AND profile_snapshot=$5 AND selection_weight IS NULL
