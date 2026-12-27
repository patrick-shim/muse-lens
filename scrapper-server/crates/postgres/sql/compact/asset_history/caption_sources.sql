-- Keyset by version. Never use a historical filename to open the current NAS.
SELECT DISTINCT ON (v.id) r.*, i.relative_path AS relative_path
FROM library.receipts r
JOIN (SELECT e.asset_id,e.location_id AS catalog_file_instance_id,e.file_id AS catalog_media_object_id,
   (d->>'id')::bigint AS id,d->>'deleted_at' AS deleted_at,(d->>'byte_size')::bigint AS byte_size,
   d->>'sha256' AS sha256,d->>'sha512' AS sha512,d->>'blake3' AS blake3
 FROM library.events e CROSS JOIN LATERAL library.fact_detail(e.event_type,e.source_key) AS d
 WHERE e.event_type='file_version') v ON v.id=r.verified_file_version_id
 AND v.asset_id=r.asset_id AND v.deleted_at IS NULL
JOIN library.photo_locations i ON i.id=v.catalog_file_instance_id
 AND i.state IN ('retained','conflicting') AND i.absent_at IS NULL AND i.deleted_at IS NULL AND i.verified_at IS NOT NULL
JOIN library.photos m ON m.id=i.file_id AND m.id=v.catalog_media_object_id
JOIN library.storage_roots a ON a.location_key=i.storage_location_key
WHERE r.kind='asset' AND r.agent_id=$1 AND r.state='retained' AND v.id>$2
 AND a.archive_uuid=$3 AND a.enabled AND a.verification_status='healthy'
 AND i.observed_byte_size=m.byte_size AND m.hash_completeness='complete_triple_hash'
 AND (r.byte_size,r.sha256,r.sha512,r.blake3)=(m.byte_size,m.sha256,m.sha512,m.blake3)
 AND (v.byte_size,v.sha256,v.sha512,v.blake3)=(m.byte_size,m.sha256,m.sha512,m.blake3)
 AND (m.current_caption_id IS NULL OR EXISTS(SELECT FROM library.processing_tasks t WHERE t.file_id=m.id AND t.kind='caption'
             AND t.state IN ('waiting','leased') AND t.requested_by IS NOT NULL))
ORDER BY v.id,r.id LIMIT 16
