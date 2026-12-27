SELECT jsonb_strip_nulls(to_jsonb(record))
FROM (
    SELECT states.post_id, posts.shortcode, posts.canonical_url,
        -- An app goes through the positions downwards once it reached the end of the grid,
        -- and upwards before that. New posts come before the ones that are opened again.
        CASE WHEN states.discovery_disposition <> 'missing_photo' THEN states.discovery_position
             WHEN jobs.reached_end THEN 0 ELSE 1000000 END AS discovery_position,
        states.membership_state,
        CASE WHEN $5::boolean AND states.job_state='acquisition_skipped' THEN TRUE END AS acquisition_skipped,
        CASE WHEN $5::boolean AND states.job_state='acquisition_skipped' THEN states.defer_stage END AS skip_stage,
        CASE WHEN $5::boolean AND states.job_state='acquisition_skipped' THEN states.defer_reason END AS skip_reason,
        CASE WHEN states.job_state = 'ownership_skipped' THEN TRUE END AS ownership_skipped,
        CASE WHEN $4::boolean AND states.membership_state = 'unresolved'  AND states.job_state = 'discovered'
  AND states.date_action IS NULL
  AND states.published_at_utc IS NULL
  AND states.publication_calendar_date IS NULL
  AND states.inspected_at IS NULL
  AND NOT states.carousel_complete
  AND states.expected_assets IS NULL
  AND posts.status <> 'complete'
  AND NOT posts.carousel_complete
  AND NOT EXISTS (SELECT 1 FROM library.post_photos assets WHERE assets.post_id = posts.id)
 THEN TRUE END AS ownership_skip_eligible
    FROM library.job_posts states
    JOIN library.posts posts ON posts.id = states.post_id
    JOIN library.jobs jobs ON jobs.id = states.job_id
    WHERE states.job_id = $1 AND states.job_state <> 'history_terminal' AND states.post_id > $2
    ORDER BY states.post_id
    LIMIT $3
) record

