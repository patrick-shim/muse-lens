-- The photos of the page are chosen first: the view is worked out for those alone.
-- OFFSET 0 has the places looked up photo by photo, from the newest until the page is full.
SELECT to_jsonb(p) FROM (
 SELECT file_id, filename, byte_size, sha256, sha512, blake3, pixel_width, pixel_height,
        exif_present, exif_orientation, person_result, caption, caption_origin, provider,
        model, locations, sources
 FROM library.photo_library
 WHERE file_id = ANY(ARRAY(
  SELECT m.id FROM library.photos m
  WHERE m.id < coalesce($1::bigint, 9223372036854775807)
   AND EXISTS(SELECT FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
    WHERE l.file_id=m.id AND l.state IN ('retained','conflicting') AND r.enabled OFFSET 0)
  ORDER BY m.id DESC LIMIT $2))
) p ORDER BY p.file_id DESC
