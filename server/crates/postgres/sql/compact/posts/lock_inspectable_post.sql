SELECT
    states.*,
    posts.published_at_utc AS prior_utc,
    posts.publication_calendar_date AS prior_date,
    runs.resolved_config,
    CASE WHEN jobs.started_at = jobs.created_at THEN jobs.created_at ELSE campaigns.created_at END AS scope_cutoff
FROM (SELECT j.*,j.id AS job_id,j.current_run_id AS run_id FROM library.jobs j WHERE j.current_run_id IS NOT NULL) sessions
    JOIN library.job_posts states ON states.job_id = sessions.job_id
        AND states.scan_id = sessions.scan_id
    JOIN (SELECT p.*,p.carousel_complete::integer AS source_carousel_flag FROM library.posts p) posts ON posts.id = states.post_id
    JOIN library.job_runs runs ON runs.id = $1
    JOIN library.jobs jobs ON jobs.id = sessions.job_id
    JOIN library.campaigns campaigns ON campaigns.id = jobs.campaign_id
WHERE
    sessions.job_id = $2
    AND posts.shortcode = $3
    AND sessions.browser_sealed_at IS NULL
    AND sessions.run_id = $1
    AND states.membership_state = 'verified'
FOR UPDATE
    OF states,
    posts
