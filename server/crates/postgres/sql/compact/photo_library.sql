-- The one answer to: is this photo on the NAS, which photo does its post show, and does it
-- belong on the list of removed photos. Nothing about it is stored. A root without an archive
-- holds only early records, not files. One that is off still holds its files.
CREATE VIEW library.photo_presence AS
SELECT p.id AS file_id, here.present,
       CASE WHEN here.present THEN p.id ELSE (
           WITH RECURSIVE edits(id,made) AS (
               SELECT file_id,created_at FROM library.photo_links WHERE related_file_id=p.id AND reason='edited'
               UNION ALL
               SELECT k.file_id,k.created_at FROM edits e
               JOIN library.photo_links k ON k.related_file_id=e.id AND k.reason='edited')
           SELECT e.id FROM edits e WHERE EXISTS(SELECT FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
               WHERE r.archive_uuid IS NOT NULL AND l.file_id=e.id AND l.state IN ('retained','conflicting'))
           ORDER BY e.made DESC,e.id DESC LIMIT 1) END AS shown_file_id,
       p.removed_at,
       p.removed_at IS NOT NULL AND NOT here.present
       AND NOT EXISTS(
           WITH RECURSIVE origins(id) AS (
               SELECT related_file_id FROM library.photo_links WHERE file_id=p.id AND reason='edited'
               UNION ALL
               SELECT k.related_file_id FROM origins o JOIN library.photo_links k ON k.file_id=o.id AND k.reason='edited')
           SELECT FROM origins o JOIN library.photo_locations l ON l.file_id=o.id
           JOIN library.storage_roots r ON r.location_key=l.storage_location_key
           WHERE r.archive_uuid IS NOT NULL AND l.state IN ('retained','conflicting'))
       AND NOT EXISTS(
           WITH RECURSIVE edits(id) AS (
               SELECT file_id FROM library.photo_links WHERE related_file_id=p.id AND reason='edited'
               UNION ALL
               SELECT k.file_id FROM edits e JOIN library.photo_links k ON k.related_file_id=e.id AND k.reason='edited')
           SELECT FROM edits e JOIN library.photo_locations l ON l.file_id=e.id
           JOIN library.storage_roots r ON r.location_key=l.storage_location_key
           WHERE r.archive_uuid IS NOT NULL AND l.state IN ('retained','conflicting')) AS removed
FROM library.photos p
CROSS JOIN LATERAL (SELECT EXISTS(SELECT FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
    WHERE r.archive_uuid IS NOT NULL AND l.file_id=p.id AND l.state IN ('retained','conflicting')) AS present) here;
-- One byte identity per row. Separate aggregates avoid source x path x caption fanout.
CREATE VIEW library.photo_library WITH (security_barrier=true) AS
SELECT p.id AS file_id, loc.filename, loc.relative_path, loc.mac_path, loc.windows_path,
       loc.linux_path, loc.locations, src.sources, src.downloaded_at, loc.verified_at,
       loc.archive_status, p.byte_size, p.sha256, p.sha512, p.blake3, p.hash_completeness,
       p.detected_mime_type,p.image_format,p.pixel_width,p.pixel_height,
       p.display_width,p.display_height,p.color_mode,p.bits_per_channel,
       p.has_alpha,p.frame_count,p.is_animated,p.exif_present,p.exif_orientation,
       p.exif_sha256,p.icc_profile_sha256,p.metadata_extractor,p.metadata_extractor_version,
       p.person_result,p.person_confidence,p.person_policy,p.person_checked_at,
       c.id AS caption_id,c.caption,c.origin AS caption_origin,c.provider,c.model,
       c.prompt_revision,c.created_at AS captioned_at,p.created_at,p.first_observed_at,
       h.phash,h.dhash,h.ahash,h.hash_profile
FROM library.photos p
CROSS JOIN LATERAL (
    SELECT (array_agg(filename ORDER BY location_id))[1] AS filename,
           (array_agg(relative_path ORDER BY location_id))[1] AS relative_path,
           (array_agg(mac_path ORDER BY location_id))[1] AS mac_path,
           (array_agg(windows_path ORDER BY location_id))[1] AS windows_path,
           (array_agg(linux_path ORDER BY location_id))[1] AS linux_path,
           (array_agg(verified_at ORDER BY location_id))[1] AS verified_at,
           (array_agg(archive_status ORDER BY location_id))[1] AS archive_status,
           jsonb_agg(to_jsonb(paths) ORDER BY location_id) AS locations
    FROM (
        SELECT l.id AS location_id,l.storage_location_key,r.archive_uuid,
               l.filename,l.relative_path,l.state,l.verified_at,
               r.verification_status AS archive_status,
               r.mac_root||'/'||l.relative_path AS mac_path,
               r.linux_root||'/'||l.relative_path AS linux_path,
               r.windows_root||chr(92)||replace(l.relative_path,'/',chr(92)) AS windows_path
        FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
        WHERE l.file_id=p.id AND l.state IN ('retained','conflicting') AND r.enabled
    ) paths HAVING count(*)>0
) loc
CROSS JOIN LATERAL (
    SELECT max(a.downloaded_at) AS downloaded_at,
        coalesce(jsonb_agg(jsonb_build_object(
        'profile_id',u.id,'username',u.username,'post_id',t.id,'shortcode',t.shortcode,
        'post_url','https://www.instagram.com/p/'||t.shortcode||'/',
        'published_at',t.published_at_utc,'slide',a.slide_index,'asset_id',a.id,
        'downloaded_at',a.downloaded_at,'original_detection',a.detection_result,
        'confidence',a.detection_confidence,'detector',a.detector_name,
        'detector_version',a.detector_version,
        'job_ids',ARRAY(SELECT rr.job_id FROM library.receipts rr
                    WHERE rr.asset_id=a.id AND rr.kind='asset'
                      AND (rr.byte_size,rr.sha256,rr.sha512,rr.blake3)=(o.byte_size,o.sha256,o.sha512,o.blake3)
                    ORDER BY rr.job_id))
        ORDER BY t.id,a.slide_index),'[]'::jsonb) AS sources
    -- Its own posts, and those of the photos it was edited from while they show this one.
    FROM (SELECT p.id UNION ALL
        SELECT s.file_id FROM (
            WITH RECURSIVE origins(id) AS (
                SELECT related_file_id FROM library.photo_links WHERE file_id=p.id AND reason='edited'
                UNION ALL
                SELECT k.related_file_id FROM origins JOIN library.photo_links k ON k.file_id=origins.id AND k.reason='edited')
            SELECT id FROM origins) origin
        JOIN library.photo_presence s ON s.file_id=origin.id AND s.shown_file_id=p.id) shows(id)
    JOIN library.photos o ON o.id=shows.id JOIN library.post_photos a ON a.file_id=o.id
    JOIN library.posts t ON t.id=a.post_id JOIN library.profiles u ON u.id=t.profile_id
) src
LEFT JOIN library.captions c ON c.file_id=p.id AND c.id=p.current_caption_id
LEFT JOIN library.photo_hashes h ON h.file_id=p.id;
