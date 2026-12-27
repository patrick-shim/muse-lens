SELECT posts.shortcode, discoveries.position::bigint AS position, discoveries.pin_state
FROM (SELECT p.*,p.id AS profile_id FROM library.profiles p WHERE sync_created_at IS NOT NULL) sync
JOIN (SELECT e.scan_id,e.post_id,(d->>'position')::integer AS position,d->>'pin_state' AS pin_state,(d->>'is_new')::integer AS is_new,d->>'seen_at' AS seen_at FROM library.events e CROSS JOIN LATERAL (SELECT library.fact_detail('discovery',e.source_key) AS d) latest WHERE e.event_type='discovery') discoveries ON discoveries.scan_id = sync.committed_scan_id
JOIN (SELECT p.*,p.carousel_complete::integer AS source_carousel_flag FROM library.posts p) posts ON posts.id = discoveries.post_id
JOIN (SELECT j.*,j.id AS job_id,j.current_run_id AS run_id FROM library.jobs j WHERE j.current_run_id IS NOT NULL) sessions ON sessions.scan_id = discoveries.scan_id
JOIN library.jobs jobs ON jobs.id = sessions.job_id
JOIN library.campaigns campaigns ON campaigns.id = jobs.campaign_id
JOIN library.job_posts states ON states.job_id = jobs.id AND states.post_id = posts.id
WHERE sync.profile_id = $1
  AND discoveries.pin_state = 'unpinned'
  AND states.membership_state = 'verified'
  AND states.job_state NOT IN ('ownership_skipped','acquisition_skipped')
  AND states.published_at_utc <= CASE WHEN jobs.started_at = jobs.created_at THEN jobs.created_at ELSE campaigns.created_at END
ORDER BY discoveries.position, posts.id
LIMIT $2
