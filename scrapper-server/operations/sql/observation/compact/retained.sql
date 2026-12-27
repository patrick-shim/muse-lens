SELECT versions.id AS version_id,assets.id AS asset_id,posts.id AS post_id,
       assets.slide_index,assets.kind AS asset_kind,files.id AS file_instance_id,files.media_object_id,
       files.storage_location_key,files.relative_directory,files.filename,
       objects.byte_size,objects.sha256,objects.sha512,objects.blake3,
       objects.hash_completeness AS object_completeness,
       versions.hash_completeness AS version_completeness,
       jsonb_build_array(versions.byte_size,versions.sha256,versions.sha512,
                         versions.blake3,versions.hash_completeness) AS declared_version_identity,
       CASE
         WHEN versions.catalog_media_object_id IS DISTINCT FROM objects.id THEN 'media_object_identity'
         WHEN versions.byte_size IS DISTINCT FROM objects.byte_size THEN 'byte_size'
         WHEN versions.sha256 IS DISTINCT FROM objects.sha256 THEN 'sha256'
         WHEN versions.sha512 IS NOT NULL AND objects.sha512 IS NOT NULL
              AND versions.sha512 IS DISTINCT FROM objects.sha512 THEN 'sha512'
         WHEN versions.blake3 IS DISTINCT FROM objects.blake3 THEN 'blake3'
         WHEN NOT((versions.hash_completeness='complete_triple_hash' AND versions.sha512 IS NOT NULL)
              OR (versions.hash_completeness='legacy_dual_hash' AND versions.sha512 IS NULL)) THEN 'version_completeness'
         WHEN NOT((objects.hash_completeness='complete_triple_hash' AND objects.sha512 IS NOT NULL)
              OR (objects.hash_completeness='legacy_dual_hash' AND objects.sha512 IS NULL)) THEN 'object_completeness'
         ELSE 'none'
       END AS binding_failure,
       (versions.catalog_media_object_id=objects.id
        AND versions.byte_size=objects.byte_size
        AND versions.sha256=objects.sha256
        AND versions.blake3=objects.blake3
        AND (versions.sha512 IS NULL OR objects.sha512 IS NULL OR versions.sha512=objects.sha512)
        AND ((versions.hash_completeness='complete_triple_hash' AND versions.sha512 IS NOT NULL)
             OR (versions.hash_completeness='legacy_dual_hash' AND versions.sha512 IS NULL))
        AND ((objects.hash_completeness='complete_triple_hash' AND objects.sha512 IS NOT NULL)
             OR (objects.hash_completeness='legacy_dual_hash' AND objects.sha512 IS NULL))) AS binding_valid
FROM library.posts posts
JOIN library.post_photos assets ON assets.post_id=posts.id
JOIN (SELECT (current_fact.body->>'id')::bigint AS id,t.asset_id AS asset_id,(current_fact.body->>'attempt_id')::bigint AS attempt_id,(current_fact.body->>'origin')::text AS origin,(current_fact.body->>'retention_outcome')::text AS retention_outcome,(current_fact.body->>'filename')::text AS filename,(current_fact.body->>'source_username')::text AS source_username,(current_fact.body->>'file_suffix')::text AS file_suffix,(current_fact.body->>'response_content_type')::text AS response_content_type,(current_fact.body->>'detected_mime_type')::text AS detected_mime_type,(current_fact.body->>'image_format')::text AS image_format,(current_fact.body->>'byte_size')::bigint AS byte_size,(current_fact.body->>'sha256')::text AS sha256,(current_fact.body->>'sha512')::text AS sha512,(current_fact.body->>'blake3')::text AS blake3,(current_fact.body->>'hash_completeness')::text AS hash_completeness,(current_fact.body->>'pixel_width')::integer AS pixel_width,(current_fact.body->>'pixel_height')::integer AS pixel_height,(current_fact.body->>'display_width')::integer AS display_width,(current_fact.body->>'display_height')::integer AS display_height,(current_fact.body->>'color_mode')::text AS color_mode,(current_fact.body->>'bits_per_channel')::integer AS bits_per_channel,(current_fact.body->>'has_alpha')::integer AS has_alpha,(current_fact.body->>'frame_count')::integer AS frame_count,(current_fact.body->>'is_animated')::integer AS is_animated,(current_fact.body->>'exif_orientation')::integer AS exif_orientation,(current_fact.body->>'exif_present')::integer AS exif_present,(current_fact.body->>'exif_sha256')::text AS exif_sha256,(current_fact.body->>'icc_profile_sha256')::text AS icc_profile_sha256,(current_fact.body->>'file_mtime_ns')::bigint AS file_mtime_ns,(current_fact.body->>'metadata_extractor')::text AS metadata_extractor,(current_fact.body->>'metadata_extractor_version')::text AS metadata_extractor_version,(current_fact.body->>'metadata_error')::text AS metadata_error,(current_fact.body->>'source_host')::text AS source_host,(current_fact.body->>'source_path')::text AS source_path,(current_fact.body->>'source_url_sha256')::text AS source_url_sha256,(current_fact.body->>'response_url_sha256')::text AS response_url_sha256,(current_fact.body->>'http_status')::integer AS http_status,(current_fact.body->>'response_content_length')::bigint AS response_content_length,(current_fact.body->>'response_etag_sha256')::text AS response_etag_sha256,(current_fact.body->>'response_last_modified')::text AS response_last_modified,(current_fact.body->>'duration_ms')::integer AS duration_ms,(current_fact.body->>'observed_at')::text AS observed_at,(current_fact.body->>'deleted_at')::text AS deleted_at,t.file_id AS catalog_media_object_id,(current_fact.body->>'catalog_source_record_id')::bigint AS catalog_source_record_id,(current_fact.body->>'catalog_media_source_link_id')::bigint AS catalog_media_source_link_id,t.location_id AS catalog_file_instance_id,(current_fact.body->>'catalog_provenance_event_id')::bigint AS catalog_provenance_event_id FROM library.events t CROSS JOIN LATERAL (SELECT coalesce((SELECT rev.detail FROM library.events rev
 WHERE rev.event_type='file_version_revision' AND rev.source_key::jsonb->>0=t.source_key
 ORDER BY rev.id DESC LIMIT 1),t.detail) AS body) current_fact WHERE t.event_type='file_version') versions ON versions.asset_id=assets.id
JOIN (SELECT t.id AS id,t.file_id AS media_object_id,t.storage_location_key AS storage_location_key,t.relative_directory AS relative_directory,t.filename AS filename,t.state AS state,t.observed_byte_size AS observed_byte_size,t.observed_mtime_ns AS observed_mtime_ns,t.created_at AS created_at,t.verified_at AS verified_at,t.deleted_at AS deleted_at,t.last_seen_at AS last_seen_at FROM library.photo_locations t WHERE TRUE) files ON files.id=versions.catalog_file_instance_id
JOIN library.photos objects ON objects.id=files.media_object_id
WHERE posts.profile_id=$1 AND versions.deleted_at IS NULL
  AND files.state='retained' AND files.deleted_at IS NULL
ORDER BY versions.id,files.id LIMIT $2
