-- A post is finished when its job ends. A job that was cancelled, or that failed on another
-- post, left the ones it took unfinished, and every later job opened their pages again. So
-- before posts are chosen, those of profile $1 that a job took with every slide are
-- finished. A photo of them that is not on the NAS is then missing like any other. A post
-- whose slides were corrected is left to the job that reads it again. A correction of the kind
-- of a slide is only in the audit.
WITH finished AS (
    UPDATE library.posts SET status = 'complete',
        completed_at = coalesce(completed_at, $2), updated_at = $2
    WHERE profile_id = $1 AND status <> 'complete' AND skip_reason IS NULL
      AND carousel_complete AND published_at_utc IS NOT NULL
      AND publication_calendar_date IS NOT NULL
      AND EXISTS (SELECT FROM library.job_posts t
          WHERE t.post_id = posts.id AND t.carousel_complete AND t.job_state IN ('actionable', 'accepted'))
      -- As an array, so that the long audit is read once.
      AND id::text <> ALL (ARRAY(SELECT e.detail->>'target_id' FROM library.events e
          WHERE e.event_type = 'audit' AND e.detail->>'action' = 'post.carousel.kind.correct'
            AND e.detail->>'target_id' IS NOT NULL))
      AND expected_assets = (SELECT count(*) FROM library.post_photos a
          WHERE a.post_id = posts.id AND a.slide_index BETWEEN 1 AND posts.expected_assets
            AND a.status IN ('saved', 'filtered', 'skipped_video'))
      AND NOT EXISTS (SELECT FROM library.post_photos a
          JOIN library.events e ON e.asset_id = a.id AND e.event_type IN ('correction', 'corrected_slide')
          WHERE a.post_id = posts.id)
      AND NOT EXISTS (SELECT FROM library.events e WHERE e.post_id = posts.id AND e.event_type = 'correction')
    RETURNING id, published_at_utc::timestamptz AS published, publication_calendar_date::date AS day
), done AS (
    -- A job that waits to go on does not open them either.
    UPDATE library.job_posts t SET job_state = 'history_terminal', updated_at = clock_timestamp(),
        date_action = 'process', inspected_at = coalesce(inspected_at, clock_timestamp()),
        published_at_utc = published, publication_calendar_date = day
    FROM finished, library.jobs j
    WHERE t.post_id = finished.id AND j.id = t.job_id AND j.state = 'queued'
      AND t.job_state = 'discovered' AND t.membership_state = 'verified'
)
SELECT count(*) FROM finished
