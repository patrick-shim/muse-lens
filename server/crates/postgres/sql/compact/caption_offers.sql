-- Few photos of a grown library wait. They are found first, and then the places of one after the
-- other until there are enough. $4: only those that the owner asked for. As one join PostgreSQL reads every place there is.
WITH wanted AS MATERIALIZED (SELECT id FROM library.photos WHERE current_caption_id IS NULL
            AND (person_result IS NULL OR person_result IN ('human','uncertain')) AND id<$1
           UNION ALL SELECT p.id FROM library.processing_tasks t JOIN library.photos p ON p.id=t.file_id WHERE t.kind='caption'
            AND t.state IN ('waiting','leased') AND t.requested_by IS NOT NULL AND p.id<$1
            AND (p.current_caption_id IS NOT NULL OR p.person_result IN ('no_human','error')))
SELECT m.id,m.current_caption_id IS NOT NULL AS captioned,m.byte_size,m.sha256,m.sha512,m.blake3,k.folders,k.names,
           -- An app judged these bytes before the server kept them, the owner chose the photo, or asks.
           (coalesce(m.person_result IN ('human','uncertain'),false) OR EXISTS(SELECT FROM library.post_photos p JOIN library.receipts r ON r.asset_id=p.id AND r.kind='asset'
             WHERE p.file_id=m.id AND r.state='retained' AND (r.byte_size,r.sha256,r.sha512,r.blake3)=(m.byte_size,m.sha256,m.sha512,m.blake3)
              AND (r.analysis->'report'->'analysis'->>'decision' IN ('human','uncertain') OR r.analysis->'report'->'analysis'->>'wanted'='true'))
            OR EXISTS(SELECT FROM library.processing_tasks t WHERE t.file_id=m.id AND t.kind='caption'
             AND t.state IN ('waiting','leased') AND t.requested_by IS NOT NULL)) AS person_checked,
           (SELECT t.id FROM library.processing_tasks t WHERE t.file_id=m.id AND t.kind='caption'
             AND t.state IN ('waiting','leased') AND t.requested_by IS NOT NULL) AS request
           FROM (SELECT id FROM wanted WHERE NOT $4 OR EXISTS(SELECT FROM library.processing_tasks t WHERE t.file_id=wanted.id
            AND t.kind='caption' AND t.state IN ('waiting','leased') AND t.requested_by IS NOT NULL) ORDER BY id DESC) w
           JOIN library.photos m ON m.id=w.id AND m.hash_completeness='complete_triple_hash'
           CROSS JOIN LATERAL (SELECT array_agg(coalesce(i.relative_directory,'') ORDER BY i.id) AS folders,array_agg(i.filename::text ORDER BY i.id) AS names
            FROM library.photo_locations i JOIN library.storage_roots a ON a.location_key=i.storage_location_key
            WHERE i.file_id=m.id AND a.archive_uuid=$2 AND a.enabled AND a.verification_status='healthy'
            AND i.state IN ('retained','conflicting') AND i.absent_at IS NULL AND i.deleted_at IS NULL AND i.verified_at IS NOT NULL
            AND i.observed_byte_size=m.byte_size) k
           WHERE k.folders IS NOT NULL
           AND EXISTS(SELECT FROM library.clients WHERE kind='desktop' AND id=$3 AND enabled AND revoked_at IS NULL)
           ORDER BY m.id DESC LIMIT 32
