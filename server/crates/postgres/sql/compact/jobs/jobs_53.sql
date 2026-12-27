UPDATE library.jobs SET campaign_id=$1,campaign_position=1 WHERE campaign_id=$2 AND id=$3 AND selection_weight IS NOT NULL
