SELECT posts.status, posts.published_at_utc, states.membership_state, states.job_state,
    $4::boolean AND posts.status <> 'complete' AND NOT posts.carousel_complete
      AND EXISTS (
          SELECT 1
          FROM library.job_posts prior
          WHERE prior.post_id = posts.id AND prior.job_state = 'ownership_skipped'
      )
      AND NOT EXISTS (SELECT 1 FROM (SELECT a.*,a.file_id AS catalog_media_object_id,a.location_id AS catalog_file_instance_id FROM library.post_photos a) assets WHERE assets.post_id = posts.id)
      AS remembered_skip
FROM (SELECT p.*,p.carousel_complete::integer AS source_carousel_flag FROM library.posts p) posts
LEFT JOIN library.job_posts states ON states.job_id = $2 AND states.post_id = posts.id
WHERE posts.profile_id = $1 AND posts.shortcode = $3
