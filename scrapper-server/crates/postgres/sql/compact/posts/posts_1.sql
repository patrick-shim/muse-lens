SELECT states.post_id FROM library.job_posts states
             JOIN (SELECT j.*,j.id AS job_id,j.current_run_id AS run_id FROM library.jobs j WHERE j.current_run_id IS NOT NULL) sessions ON sessions.job_id=states.job_id AND sessions.scan_id=states.scan_id
             JOIN library.job_runs runs ON runs.id=sessions.run_id
             JOIN (SELECT p.*,p.carousel_complete::integer AS source_carousel_flag FROM library.posts p) posts ON posts.id=states.post_id
             JOIN library.jobs jobs ON jobs.id=states.job_id AND jobs.profile_id=posts.profile_id
             WHERE states.job_id=$1 AND sessions.run_id=$2 AND posts.shortcode=$3
               AND sessions.browser_sealed_at IS NULL AND (sessions.reached_end OR sessions.discovery_closed)
               AND ((NOT $4::boolean AND states.membership_state='verified')
                    OR ($4::boolean AND states.membership_state='unresolved' AND sessions.reached_end
                        AND NOT sessions.coverage_incomplete
                        AND NOT EXISTS (
                            SELECT 1 FROM (SELECT e.job_id,e.scan_id,e.pass_number,e.post_id,d->>'shortcode' AS shortcode,(d->>'position')::integer AS position,d->>'pin_state' AS pin_state,(d->>'seen_at')::timestamptz AS seen_at,d->>'membership_state' AS membership_state FROM library.events e CROSS JOIN LATERAL (SELECT library.fact_detail('observed_post',e.source_key) AS d) latest WHERE e.event_type='observed_post') members
                            WHERE members.job_id=states.job_id AND members.scan_id=states.scan_id
                            GROUP BY members.pass_number
                            HAVING (runs.resolved_config #>> '{run,scan_post_limit}')::bigint > 0
                               AND count(*) >= (runs.resolved_config #>> '{run,scan_post_limit}')::bigint)))
               AND states.job_state IN ('discovered','actionable','deferred_error')
             FOR UPDATE OF states
