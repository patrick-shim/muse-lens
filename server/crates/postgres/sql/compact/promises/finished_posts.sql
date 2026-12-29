-- A finished post has as many slides as Instagram showed, and each came to its end. A job that
-- reads the post again may be in the middle of it.
SELECT 'post ' || t.id AS id FROM library.posts t
LEFT JOIN (SELECT s.post_id, count(*) AS slides,
        bool_and(s.status IN ('saved', 'filtered', 'skipped_video')) AS ended
    FROM library.post_photos s
    WHERE NOT EXISTS (SELECT FROM library.events e WHERE e.event_type = 'corrected_slide' AND e.asset_id = s.id)
    GROUP BY s.post_id) held ON held.post_id = t.id
WHERE t.status = 'complete' AND t.carousel_complete AND t.expected_assets IS NOT NULL
  AND (t.expected_assets <> coalesce(held.slides, 0) OR NOT coalesce(held.ended, true))
  AND NOT EXISTS (SELECT FROM library.jobs j
      WHERE j.profile_id = t.profile_id AND j.state IN ('queued', 'leased', 'running', 'processing', 'paused'))
