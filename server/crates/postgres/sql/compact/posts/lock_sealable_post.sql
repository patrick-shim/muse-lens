SELECT
    posts.id::bigint AS post_id,
    posts.carousel_complete::integer AS source_carousel_complete,
    posts.expected_assets AS source_expected_assets,
    states.job_state,
    states.date_action,
    states.carousel_complete,
    states.expected_assets,
    runs.resolved_config
FROM library.jobs jobs
JOIN library.job_runs runs ON runs.job_id = jobs.id AND runs.id = $2
JOIN (SELECT j.*,j.id AS job_id,j.current_run_id AS run_id FROM library.jobs j WHERE j.current_run_id IS NOT NULL) sessions ON sessions.job_id = jobs.id
JOIN library.job_posts states ON states.job_id = jobs.id
    AND states.scan_id = sessions.scan_id
JOIN (SELECT p.*,p.carousel_complete::integer AS source_carousel_flag FROM library.posts p) posts ON posts.id = states.post_id
    AND posts.profile_id = jobs.profile_id AND posts.shortcode = $1
WHERE jobs.id = $3 AND jobs.state IN ('leased', 'running')
    AND sessions.run_id = $2 AND (sessions.discovery_closed OR sessions.reached_end)
    AND states.membership_state = 'verified'
    AND sessions.browser_sealed_at IS NULL
FOR UPDATE OF posts, states
