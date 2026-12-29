SELECT states.post_id
FROM (SELECT j.*,j.id AS job_id,j.current_run_id AS run_id FROM library.jobs j WHERE j.current_run_id IS NOT NULL) sessions
JOIN library.job_posts states
  ON states.job_id = sessions.job_id AND states.scan_id = sessions.scan_id
JOIN library.jobs jobs ON jobs.id = sessions.job_id
JOIN (SELECT p.*,p.carousel_complete::integer AS source_carousel_flag FROM library.posts p) posts ON posts.id = states.post_id AND posts.profile_id = jobs.profile_id
WHERE sessions.job_id = $1
  AND sessions.run_id = $2
  AND posts.shortcode = $3
  AND sessions.browser_sealed_at IS NULL
  -- Before the end of the list a later read may still verify the post.
  AND (sessions.reached_end OR sessions.discovery_closed OR states.membership_state = 'verified')
