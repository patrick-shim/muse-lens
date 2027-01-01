-- Post $2 of job $1 is somebody else's. The app read that on its page, so the page counts as opened.
UPDATE library.job_posts SET job_state='ownership_skipped',frontier_member=FALSE,
    date_action=CASE WHEN job_state='deferred_limit' THEN NULL ELSE date_action END,
    inspected_at=coalesce(inspected_at,clock_timestamp()),updated_at=clock_timestamp()
WHERE job_id=$1 AND post_id=$2
