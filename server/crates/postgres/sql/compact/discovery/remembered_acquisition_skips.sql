WITH remembered AS (
    SELECT current.post_id, remembered_prior.defer_stage, remembered_prior.defer_reason, remembered_prior.deferred_at
    FROM library.job_posts current
    JOIN library.jobs job ON job.id=current.job_id
    JOIN (SELECT p.*,p.carousel_complete::integer AS source_carousel_flag FROM library.posts p) post ON post.id=current.post_id AND post.profile_id=job.profile_id
    CROSS JOIN LATERAL (
        SELECT prior.defer_stage, prior.defer_reason, prior.deferred_at
        FROM library.job_posts prior
        JOIN library.jobs prior_job ON prior_job.id=prior.job_id AND prior_job.profile_id=job.profile_id
        WHERE prior.post_id=current.post_id AND prior.job_state='acquisition_skipped'
        ORDER BY prior.deferred_at DESC, prior.job_id
        LIMIT 1
    ) remembered_prior
    WHERE current.job_id=$1 AND current.scan_id=$2 AND current.job_state='discovered'
      AND current.discovery_disposition<>'missing_photo'
)
UPDATE library.job_posts current
SET job_state='acquisition_skipped', frontier_member=FALSE,
    membership_state=CASE WHEN remembered.defer_stage<>'membership' THEN 'verified' ELSE current.membership_state END,
    defer_stage=remembered.defer_stage, defer_reason=remembered.defer_reason,
    deferred_at=remembered.deferred_at, updated_at=clock_timestamp()
FROM remembered WHERE current.job_id=$1 AND current.post_id=remembered.post_id
