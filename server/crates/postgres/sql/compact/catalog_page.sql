SELECT to_jsonb(p) FROM (
 SELECT file_id, filename, byte_size, sha256, sha512, blake3, pixel_width, pixel_height,
        exif_present, exif_orientation, person_result, caption, caption_origin, provider,
        model, locations, sources
 FROM library.photo_library
 WHERE ($1::bigint IS NULL OR file_id < $1)
 ORDER BY file_id DESC LIMIT $2
) p ORDER BY p.file_id DESC
