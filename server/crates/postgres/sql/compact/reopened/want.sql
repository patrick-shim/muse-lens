-- The owner chose photo $8 of post $7: the next run that opens the post saves it whatever the
-- person check says. Only a photo that was not saved, or that the NAS lost. No row when it is
-- another one, or when its post is somebody else's or outside the dates that apply now.
-- $9: the request, $10: who.
INSERT INTO library.events(event_type, source_key, occurred_at, actor, profile_id, post_id, asset_id, detail)
SELECT 'photo_wanted', jsonb_build_array(a.id, $9::uuid)::text, clock_timestamp(), $10, $1, posts.id, a.id, '{}'
FROM library.posts
JOIN library.post_photos a ON a.post_id = posts.id AND a.kind = 'photo' AND a.slide_index = $8
CROSS JOIN dates
WHERE posts.profile_id = $1 AND posts.shortcode = $7 AND posts.skip_reason IS NULL
  AND posts.id NOT IN (SELECT post_id FROM others)
  AND (posts.publication_calendar_date < dates.first) IS NOT TRUE
  AND (posts.publication_calendar_date > dates.last) IS NOT TRUE
  AND (a.status = 'filtered' OR EXISTS (SELECT FROM library.photo_presence p
      WHERE p.file_id = a.file_id AND p.shown_file_id IS NULL))
  AND (a.status IN ('saved', 'filtered') OR NOT EXISTS (SELECT FROM library.processing_tasks u
      WHERE u.kind = 'upload' AND u.asset_id = a.id AND u.state IN ('staged', 'processing', 'publishing')))
  AND NOT EXISTS (SELECT FROM library.events e WHERE e.event_type = 'corrected_slide' AND e.asset_id = a.id)
