INSERT INTO library.job_posts (job_id, scan_id, post_id,
    discovery_position, discovery_disposition, frontier_member, job_state, membership_state,carousel_complete,created_at,updated_at)
    VALUES ($1, $2, $3, $4, $5, $6, $7, $8,false,clock_timestamp(),clock_timestamp())
ON CONFLICT (job_id, post_id)
    DO UPDATE SET
        scan_id = EXCLUDED.scan_id,
        discovery_position = CASE WHEN job_posts.discovery_disposition = 'missing_photo'
            THEN job_posts.discovery_position ELSE EXCLUDED.discovery_position END,
        discovery_disposition = CASE WHEN job_posts.discovery_disposition = 'missing_photo'
            THEN 'missing_photo' ELSE EXCLUDED.discovery_disposition END,
        frontier_member = EXCLUDED.frontier_member,
        membership_state = CASE WHEN job_posts.membership_state = 'verified'
            THEN 'verified' ELSE EXCLUDED.membership_state END,
        job_state = CASE
            WHEN EXCLUDED.job_state = 'history_terminal'
                AND job_posts.job_state = 'discovered'
                AND job_posts.discovery_disposition <> 'missing_photo'
                THEN 'history_terminal'
            WHEN EXCLUDED.job_state = 'ownership_skipped'
                AND job_posts.job_state = 'discovered'
                AND job_posts.inspected_at IS NULL
                AND job_posts.published_at_utc IS NULL
                AND job_posts.publication_calendar_date IS NULL
                AND NOT job_posts.carousel_complete
                THEN 'ownership_skipped'
            ELSE job_posts.job_state
        END,
        updated_at = clock_timestamp()
