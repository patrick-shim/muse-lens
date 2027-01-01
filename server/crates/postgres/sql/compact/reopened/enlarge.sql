-- The owner wants larger files of photos that the app brought narrower than $8 since $9: of the
-- posts $7, or when that is empty of all finished ones, there each photo once. What the owner
-- brought or edited stays as it is, and so does a post of somebody else. The next runs open the
-- posts and take a photo only when the page has it wider. The file that is there stays.
-- $10: the request, $11: who asked.
INSERT INTO library.events(event_type, source_key, occurred_at, actor, profile_id, post_id, asset_id, detail)
SELECT 'photo_wanted', jsonb_build_array(a.id, $10::uuid)::text, clock_timestamp(), $11, $1, posts.id, a.id,
       jsonb_build_object('instead_of', a.file_id)
FROM library.posts
JOIN library.post_photos a ON a.post_id = posts.id AND a.kind = 'photo' AND a.status = 'saved'
JOIN library.photos p ON p.id = a.file_id AND p.pixel_width < $8
    AND p.added_via = 'collected' AND p.added_at >= $9
JOIN library.photo_presence here ON here.file_id = p.id AND here.present
CROSS JOIN dates
WHERE posts.profile_id = $1 AND posts.status = 'complete' AND posts.skip_reason IS NULL
  AND (cardinality($7::text[]) = 0 OR posts.shortcode = ANY($7))
  AND posts.id NOT IN (SELECT post_id FROM others)
  AND (posts.publication_calendar_date < dates.first) IS NOT TRUE
  AND (posts.publication_calendar_date > dates.last) IS NOT TRUE
  AND NOT EXISTS (SELECT FROM library.photo_links k WHERE k.reason = 'edited' AND p.id IN (k.file_id, k.related_file_id))
  AND NOT EXISTS (SELECT FROM library.events e WHERE e.event_type = 'corrected_slide' AND e.asset_id = a.id)
  AND (cardinality($7) > 0 OR NOT EXISTS (SELECT FROM library.events e
      WHERE e.event_type = 'photo_wanted' AND e.asset_id = a.id AND e.detail->>'instead_of' = a.file_id::text))
