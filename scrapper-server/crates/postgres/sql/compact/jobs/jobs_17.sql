SELECT posts.shortcode, discoveries.position::bigint AS position, discoveries.pin_state
FROM library.profiles sync
JOIN (SELECT scan_id,post_id,(library.fact_detail('discovery',source_key)->>'position')::integer AS position,library.fact_detail('discovery',source_key)->>'pin_state' AS pin_state FROM library.events WHERE event_type='discovery') discoveries ON discoveries.scan_id = sync.committed_scan_id
JOIN library.posts posts ON posts.id = discoveries.post_id
JOIN (SELECT id AS job_id,current_run_id AS run_id,scan_id,last_batch_sequence,discovery_closed,reached_end,browser_sealed_at,browser_started_at AS created_at,browser_updated_at AS updated_at,coverage_incomplete FROM library.jobs WHERE current_run_id IS NOT NULL) sessions ON sessions.scan_id = discoveries.scan_id
JOIN library.jobs jobs ON jobs.id = sessions.job_id
JOIN library.campaigns campaigns ON campaigns.id = jobs.campaign_id
JOIN library.job_posts states ON states.job_id = jobs.id AND states.post_id = posts.id
WHERE sync.id = $1
  AND discoveries.pin_state = 'unpinned'
  AND states.membership_state = 'verified'
  AND states.job_state NOT IN ('ownership_skipped','acquisition_skipped')
  AND states.published_at_utc <= CASE WHEN jobs.started_at = jobs.created_at THEN jobs.created_at ELSE campaigns.created_at END
ORDER BY discoveries.position, posts.id
LIMIT $2

