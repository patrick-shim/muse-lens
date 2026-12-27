INSERT INTO library.photos (byte_size, sha256, sha512, blake3,
    hash_completeness, detected_mime_type, image_format, pixel_width, pixel_height,
    display_width, display_height, color_mode, bits_per_channel, has_alpha,
    frame_count, is_animated, exif_orientation, exif_present, exif_sha256,
    icc_profile_sha256, metadata_extractor, metadata_extractor_version, metadata_error,
    created_at, first_observed_at)
SELECT
    byte_size,
    sha256,
    sha512,
    blake3,
    hash_completeness,
    detected_mime_type,
    image_format,
    pixel_width,
    pixel_height,
    display_width,
    display_height,
    color_mode,
    bits_per_channel,
    has_alpha,
    frame_count,
    is_animated,
    exif_orientation,
    exif_present,
    exif_sha256,
    icc_profile_sha256,
    metadata_extractor,
    metadata_extractor_version,
    metadata_error,
    created_at,
    first_observed_at
FROM
    jsonb_populate_record(NULL::library.photos, $1)
ON CONFLICT (byte_size,
    sha256,
    blake3)
    DO NOTHING
RETURNING
    id::bigint
