-- A saved slide of a photo names the photo, and the photo has or had a place.
SELECT 'slide ' || s.id AS id FROM library.post_photos s
WHERE s.status = 'saved' AND s.kind = 'photo'
  AND NOT EXISTS (SELECT FROM library.photo_locations l WHERE l.file_id = s.file_id)
