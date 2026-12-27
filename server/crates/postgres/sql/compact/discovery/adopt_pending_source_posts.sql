INSERT INTO library.job_posts (job_id, scan_id, post_id,
    discovery_position, discovery_disposition, frontier_member, job_state, membership_state,carousel_complete,created_at,updated_at)
SELECT
    $1,
    $2,
    pending.post_id,
    pending.position,
    'known_pending',
    NOT pending.remembered_skip AND EXISTS (
        SELECT
            1
        FROM (SELECT p.*,p.id AS profile_id FROM library.profiles p WHERE sync_created_at IS NOT NULL) sync
            JOIN (SELECT e.scan_id,e.post_id,(d->>'position')::integer AS position,d->>'pin_state' AS pin_state,(d->>'is_new')::integer AS is_new,d->>'seen_at' AS seen_at FROM library.events e CROSS JOIN LATERAL (SELECT library.fact_detail('discovery',e.source_key) AS d) latest WHERE e.event_type='discovery') boundary ON boundary.scan_id = sync.committed_scan_id
            JOIN (SELECT j.*,j.id AS job_id,j.current_run_id AS run_id FROM library.jobs j WHERE j.current_run_id IS NOT NULL) prior_session ON prior_session.scan_id = boundary.scan_id
            JOIN library.jobs prior_job ON prior_job.id = prior_session.job_id
            JOIN library.campaigns prior_campaign ON prior_campaign.id = prior_job.campaign_id
            JOIN library.job_posts prior_state ON prior_state.job_id = prior_job.id AND prior_state.post_id = boundary.post_id
        WHERE
            sync.profile_id = $3
            AND boundary.post_id = pending.post_id
            AND prior_state.membership_state = 'verified'
            AND prior_state.job_state NOT IN ('ownership_skipped','acquisition_skipped')
            AND prior_state.published_at_utc <= CASE WHEN prior_job.started_at = prior_job.created_at THEN prior_job.created_at ELSE prior_campaign.created_at END),
    CASE WHEN pending.remembered_skip THEN 'ownership_skipped' ELSE 'discovered' END,
    CASE WHEN EXISTS (
        SELECT 1 FROM library.job_posts prior_membership
        WHERE prior_membership.post_id = pending.post_id
          AND prior_membership.membership_state = 'verified'
    ) THEN 'verified' ELSE 'unresolved' END,false,clock_timestamp(),clock_timestamp()
FROM ( SELECT DISTINCT ON (posts.id)
        posts.id AS post_id,
        observations.position,
        $4::boolean AND NOT posts.carousel_complete
          AND EXISTS (SELECT 1 FROM library.job_posts prior
                      WHERE prior.post_id = posts.id AND prior.job_state = 'ownership_skipped')
          AND NOT EXISTS (SELECT 1 FROM (SELECT a.*,a.file_id AS catalog_media_object_id,a.location_id AS catalog_file_instance_id FROM library.post_photos a) assets WHERE assets.post_id = posts.id)
          AS remembered_skip
    FROM (SELECT p.*,p.carousel_complete::integer AS source_carousel_flag FROM library.posts p) posts
        JOIN (SELECT e.scan_id,e.post_id,(d->>'position')::integer AS position,d->>'pin_state' AS pin_state,(d->>'is_new')::integer AS is_new,d->>'seen_at' AS seen_at FROM library.events e CROSS JOIN LATERAL (SELECT library.fact_detail('discovery',e.source_key) AS d) latest WHERE e.event_type='discovery') observations ON observations.post_id = posts.id
    WHERE
        posts.profile_id = $3
        AND (posts.status <> 'complete' OR ($5::boolean AND EXISTS (
            SELECT 1 FROM library.job_posts prior
            JOIN library.jobs prior_job ON prior_job.id=prior.job_id
            WHERE prior.post_id=posts.id AND prior_job.profile_id=$3
              AND prior.job_state='acquisition_skipped' AND prior.defer_stage='membership'
        )))
    ORDER BY
        posts.id,
        observations.scan_id DESC) pending
ON CONFLICT (job_id,
    post_id)
    DO NOTHING
