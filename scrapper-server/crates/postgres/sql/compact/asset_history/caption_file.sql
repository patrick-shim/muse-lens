SELECT m.id,m.byte_size,m.sha256,m.sha512,m.blake3
FROM library.receipts r
JOIN (SELECT e.asset_id,e.location_id AS catalog_file_instance_id,e.file_id AS catalog_media_object_id,
   (d->>'id')::bigint AS id,d->>'deleted_at' AS deleted_at,(d->>'byte_size')::bigint AS byte_size,
   d->>'sha256' AS sha256,d->>'sha512' AS sha512,d->>'blake3' AS blake3
 FROM library.events e CROSS JOIN LATERAL library.fact_detail(e.event_type,e.source_key) AS d
 WHERE e.event_type='file_version') v ON v.id=r.verified_file_version_id AND v.asset_id=r.asset_id
JOIN library.photo_locations i ON i.id=v.catalog_file_instance_id
JOIN library.photos m ON m.id=i.file_id AND m.id=v.catalog_media_object_id
WHERE r.kind='asset' AND r.id=$1 AND r.agent_id=$2 AND r.state='retained' AND v.id=$3
  AND (r.byte_size,r.sha256,r.sha512,r.blake3)=(m.byte_size,m.sha256,m.sha512,m.blake3)
  AND (v.byte_size,v.sha256,v.sha512,v.blake3)=(m.byte_size,m.sha256,m.sha512,m.blake3)
