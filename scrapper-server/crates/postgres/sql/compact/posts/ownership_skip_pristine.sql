  AND states.job_state = 'discovered'
  AND states.date_action IS NULL
  AND states.published_at_utc IS NULL
  AND states.publication_calendar_date IS NULL
  AND states.inspected_at IS NULL
  AND NOT states.carousel_complete
  AND states.expected_assets IS NULL
  AND posts.status <> 'complete'
  AND NOT posts.carousel_complete
  AND NOT EXISTS (SELECT 1 FROM (SELECT a.*,a.file_id AS catalog_media_object_id,a.location_id AS catalog_file_instance_id FROM library.post_photos a) assets WHERE assets.post_id = posts.id)
