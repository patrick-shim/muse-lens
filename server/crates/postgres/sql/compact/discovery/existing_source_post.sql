SELECT posts.status, posts.published_at_utc, states.membership_state, states.job_state,
    -- Photos that came before the post was found to be somebody else's do not open it again.
    posts.status <> 'complete'
      AND EXISTS (
          SELECT 1
          FROM library.job_posts prior
          WHERE prior.post_id = posts.id AND prior.job_state = 'ownership_skipped'
      )
      AS remembered_skip,
    -- Every slide of it came to its end. Up to October the date was not kept.
    COALESCE(posts.carousel_complete AND posts.expected_assets = (SELECT count(*) FROM library.post_photos a
        WHERE a.post_id = posts.id AND a.slide_index BETWEEN 1 AND posts.expected_assets
          AND a.status IN ('saved', 'filtered', 'skipped_video')), false) AS whole
FROM (SELECT p.*,p.carousel_complete::integer AS source_carousel_flag FROM library.posts p) posts
LEFT JOIN library.job_posts states ON states.job_id = $2 AND states.post_id = posts.id
WHERE posts.profile_id = $1 AND posts.shortcode = $3
