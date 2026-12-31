-- Before job $1 goes on: posts of its list that need no opening, as they are finished. That is
-- the rule of a new list (batch/posts.rs), for posts that an earlier server put on the list or
-- that another job finished since. $2: the job takes posts until then.
-- One that is opened again for a missing photo is wanted although it is finished.
UPDATE library.job_posts t SET job_state = 'history_terminal', updated_at = clock_timestamp(),
    date_action = 'process',
    published_at_utc = coalesce(t.published_at_utc, posts.published_at_utc::timestamptz),
    publication_calendar_date = coalesce(t.publication_calendar_date, posts.publication_calendar_date::date)
FROM library.posts
WHERE t.job_id = $1 AND posts.id = t.post_id AND posts.status = 'complete'
  AND t.job_state = 'discovered' AND t.membership_state = 'verified'
  AND t.discovery_disposition <> 'missing_photo'
  AND CASE WHEN posts.published_at_utc IS NOT NULL
      THEN posts.publication_calendar_date IS NOT NULL AND posts.published_at_utc::timestamptz <= $2
      ELSE posts.carousel_complete AND posts.expected_assets = (SELECT count(*) FROM library.post_photos a
          WHERE a.post_id = posts.id AND a.slide_index BETWEEN 1 AND posts.expected_assets
            AND a.status IN ('saved', 'filtered', 'skipped_video')) END
