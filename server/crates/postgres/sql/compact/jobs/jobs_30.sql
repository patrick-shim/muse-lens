SELECT jsonb_strip_nulls(to_jsonb(record))
FROM (
    SELECT states.post_id, posts.shortcode, posts.canonical_url,
        -- An app goes through the positions downwards once it reached the end of the grid,
        -- and upwards before that. New posts come before the ones that are opened again.
        -- These keep the order in which they were chosen, so what the owner asked for is first.
        -- An app refuses the whole answer for a position outside of 0 to 1000000, so the new
        -- posts have the one half, and the others the other.
        CASE WHEN states.discovery_disposition <> 'missing_photo'
             THEN LEAST(states.discovery_position, 499999) + CASE WHEN jobs.reached_end THEN 500001 ELSE 0 END
             WHEN jobs.reached_end THEN GREATEST(500000 - states.discovery_position, 0)
             ELSE LEAST(500000 + states.discovery_position, 1000000) END AS discovery_position,
        -- Such a skip was made of a verified post, by this job or an earlier one.
        CASE WHEN states.job_state='acquisition_skipped' AND states.defer_stage<>'membership' THEN 'verified'
             ELSE states.membership_state END AS membership_state,
        CASE WHEN $5::boolean AND states.job_state='acquisition_skipped' THEN TRUE END AS acquisition_skipped,
        CASE WHEN $5::boolean AND states.job_state='acquisition_skipped' THEN states.defer_stage END AS skip_stage,
        CASE WHEN $5::boolean AND states.job_state='acquisition_skipped' THEN states.defer_reason END AS skip_reason,
        CASE WHEN states.job_state = 'ownership_skipped' THEN TRUE END AS ownership_skipped,
        CASE WHEN states.job_state IN ('accepted','outside_window') AND states.membership_state = 'verified'
             THEN TRUE END AS finished,
        CASE WHEN $4::boolean AND states.membership_state = 'unresolved'
  AND (jobs.reached_end OR jobs.discovery_closed) AND states.job_state = 'discovered'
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

