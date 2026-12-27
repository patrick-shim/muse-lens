SELECT
    jobs.profile_id,
    posts.id::bigint AS post_id,
    posts.carousel_complete::integer AS source_carousel_complete,
    posts.expected_assets AS source_expected_assets,
    runs.resolved_config,
    states.job_state,
    states.date_action,
    states.carousel_complete AS job_carousel_complete,
    states.expected_assets AS job_expected_assets
FROM
    library.jobs jobs
    JOIN library.campaigns campaigns ON campaigns.id = jobs.campaign_id
    JOIN library.job_posts states ON states.job_id = jobs.id
        AND states.scan_id = jobs.scan_id
    JOIN library.posts posts ON posts.id = states.post_id
        AND posts.profile_id = jobs.profile_id
        AND posts.shortcode = $1
    JOIN library.job_runs runs ON runs.id = $2 AND runs.job_id=jobs.id
WHERE
    jobs.id = $3
    AND jobs.browser_sealed_at IS NULL
    AND jobs.current_run_id = $2
    AND (jobs.discovery_closed OR jobs.reached_end)
    AND states.membership_state = 'verified'
    AND states.published_at_utc <= CASE WHEN jobs.started_at = jobs.created_at THEN jobs.created_at ELSE campaigns.created_at END
    AND jobs.state IN ('leased', 'running')
FOR UPDATE
    OF posts,
    states
